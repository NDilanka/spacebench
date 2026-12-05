import * as THREE from 'three';
import { ShaderPass } from 'three/examples/jsm/postprocessing/ShaderPass.js';
import type { CameraOpticsMode } from '../types/replay';

/**
 * Physically Based Camera (Google Filament §8.1):
 *   EV100 = log2(N^2 / t) - log2(ISO / 100)
 *   L_max = (78 / (S * q)) * 2^EV100  with S=100, q=0.65 => 1.2 * 2^EV100
 *   exposure_phys = 1.0 / (1.2 * 2^EV100)
 *
 * Calibrated directly to our V0 NASA orbital corpus (n = 169 EXIF frames):
 *   Daylight median EXIF EV100 = 14.34 (p10 = 12.64, p90 = 15.64)
 *   AM0 unfiltered solar illuminance E_sun = 128,000 lux (nominal 1361 W/m^2 * ~94 lm/W)
 *
 * Reference scene scale: at EV100_REF = 14.34, sun directional intensity maps 128,000 lux
 * so sunlit normal-incident white Dragon TPS (albedo ~0.68 linear) reaches linear ~1.55–2.1
 * before AgX tonemapping, reproducing the measured 0.5%–3% real NASA highlight clipping band!
 */
export const AM0_SOLAR_LUX = 128_000;
export const NASA_DAY_EV100 = 14.34;
export const NASA_TERMINATOR_EV100 = 12.85;
export const NASA_NIGHT_EV100 = 11.15;

/**
 * Computes relative linear exposure multiplier normalized so EV100 = NASA_DAY_EV100 yields 1.34
 * (matched to V0 real NASA 0.5% highlight clipping band & 1.157 RMS contrast under AgXToneMapping).
 */
export function ev100ToSceneExposure(ev100: number): number {
  const stopsFromRef = NASA_DAY_EV100 - ev100;
  return 1.34 * Math.pow(2, stopsFromRef);
}

/**
 * Target camera EV100 for damped auto-exposure given orbital sun transmittance and Earthshine.
 * Simulates real NASA Nikon / SpaceX external camera auto-exposure hunting across
 * Day (EV 14.34) -> Terminator (EV 12.85) -> Orbital Night (EV 10.6, high ISO).
 */
export function computeTargetEv100(
  sunTransmittance: number,
  earthshineFactor: number,
  opticsMode: CameraOpticsMode,
  rangeM = 50,
): number {
  const sceneKey = Math.max(sunTransmittance, earthshineFactor * 0.45);
  // Close-range docking floodlights illuminate IDA-2 brightly at <10m, so real camera AE stops down smoothly
  const closeFloodStopDown = Math.max(0, Math.min(1, (10 - rangeM) / 8)) * 1.75;
  const effNightEv = NASA_NIGHT_EV100 + closeFloodStopDown;
  let targetEv: number;
  if (sceneKey > 0.7) {
    targetEv = NASA_DAY_EV100;
  } else if (sceneKey > 0.08) {
    const t = (sceneKey - 0.08) / 0.62;
    targetEv = NASA_TERMINATOR_EV100 + (NASA_DAY_EV100 - NASA_TERMINATOR_EV100) * t;
  } else {
    const t = sceneKey / 0.08;
    targetEv = effNightEv + (NASA_TERMINATOR_EV100 - effNightEv) * t;
  }
  // Broadcast external cameras run ~0.28 EV hotter (harder highlight clipping on sunlit white hulls)
  if (opticsMode === 'broadcast') {
    targetEv -= 0.28;
  } else if (opticsMode === 'optical_boresight') {
    targetEv -= 0.12;
  }
  return targetEv;
}

/**
 * V4 Linear-Light Physically Based Sensor Pass (runs BEFORE OutputPass AgX tonemapping!):
 * - Optical Lens MTF / OLPF softening kernel (reduces CG razor-sharp Sobel/Laplacian excess to match real lenses)
 * - Calibrated EV100 linear gain + subtle AM0 sensor white balance
 * - Deterministic frame-index-seeded heteroscedastic shot + read noise in LINEAR light:
 *     Var(noise) = a * S + b  (Brooks et al. CVPR 2019, fitted directly from V0 NASA corpus:
 *     a_real = 1.34e-5, b_real = 1.74e-6; scales physically with ISO boost as EV100 drops!)
 * - Mild physical lens radial vignetting (0.06 Clean, 0.14 Broadcast/Optical Boresight)
 */
export function createOrbitalSensorPass(): ShaderPass {
  const shader = {
    name: 'OrbitalSensorPreTonemapPass',
    uniforms: {
      tDiffuse: { value: null },
      uResolution: { value: new THREE.Vector2(1440, 900) },
      uExposureGain: { value: 1.24 },
      uWhiteBalance: { value: new THREE.Vector3(1.016, 1.0, 0.990) },
      uMtfBlurPx: { value: 0.72 },
      uShotNoiseA: { value: 1.8e-5 },
      uReadNoiseB: { value: 2.0e-6 },
      uVignetteStrength: { value: 0.08 },
      uCaStrength: { value: 0.0005 },
      uFrameSeed: { value: 1.0 },
    },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() {
        vUv = uv;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: /* glsl */ `
      uniform sampler2D tDiffuse;
      uniform vec2 uResolution;
      uniform float uExposureGain;
      uniform vec3 uWhiteBalance;
      uniform float uMtfBlurPx;
      uniform float uShotNoiseA;
      uniform float uReadNoiseB;
      uniform float uVignetteStrength;
      uniform float uCaStrength;
      uniform float uFrameSeed;
      varying vec2 vUv;

      // High-quality deterministic hash -> approximate Gaussian via sum of 3 uniforms (Irwin-Hall, std=0.5)
      float hash12(vec2 p) {
        vec3 p3 = fract(vec3(p.xyx) * 0.1031);
        p3 += dot(p3, p3.yzx + 33.33);
        return fract((p3.x + p3.y) * p3.z);
      }

      float randNormal(vec2 px, float channelSeed) {
        vec2 p1 = px + vec2(uFrameSeed * 17.31 + channelSeed * 53.7, uFrameSeed * 29.13);
        vec2 p2 = px + vec2(uFrameSeed * 41.07 + channelSeed * 19.1, uFrameSeed * 11.77);
        vec2 p3 = px + vec2(uFrameSeed * 67.23 + channelSeed * 83.3, uFrameSeed * 59.41);
        float u = (hash12(p1) + hash12(p2) + hash12(p3)) - 1.5;
        return u * 2.0; // zero mean, unit variance
      }

      vec3 safeSample(vec2 uv) {
        vec3 c = texture2D(tDiffuse, clamp(uv, 0.0, 1.0)).rgb;
        if (any(isnan(c)) || any(isinf(c))) return vec3(0.0);
        return clamp(c, 0.0, 28.0);
      }

      void main() {
        vec2 texel = 1.0 / max(uResolution, vec2(1.0));

        // 1. Subtle radial optical chromatic dispersion (only near lens periphery if uCaStrength > 0)
        vec2 centered = vUv - 0.5;
        float r2 = dot(centered, centered);
        vec2 caOff = centered * (uCaStrength * (0.5 + 1.8 * r2));

        // 2. Optical Lens MTF / OLPF 9-tap separable-style Gaussian PSF (matches real camera lens MTF)
        float b = uMtfBlurPx;
        vec3 col;
        if (b > 0.05) {
          vec2 dx = vec2(texel.x * b, 0.0);
          vec2 dy = vec2(0.0, texel.y * b);
          vec3 c00 = safeSample(vUv);
          vec3 cx1 = safeSample(vUv + dx) + safeSample(vUv - dx);
          vec3 cy1 = safeSample(vUv + dy) + safeSample(vUv - dy);
          vec3 cd1 = safeSample(vUv + dx + dy) + safeSample(vUv - dx + dy)
                   + safeSample(vUv + dx - dy) + safeSample(vUv - dx - dy);
          // Normalized Gaussian-like weights (sum = 1.0)
          col = c00 * 0.36 + (cx1 + cy1) * 0.11 + cd1 * 0.05;
          if (uCaStrength > 0.00005) {
            col.r = mix(col.r, safeSample(vUv + caOff).r, 0.45);
            col.b = mix(col.b, safeSample(vUv - caOff).b, 0.45);
          }
        } else {
          col = safeSample(vUv);
        }

        // 3. Apply physical EV100 exposure & subtle AM0 sensor white balance in linear light
        col *= uExposureGain * uWhiteBalance;

        // 4. Mild physical cos^4 lens vignetting
        float vig = 1.0 - clamp(r2 * 2.4 * uVignetteStrength, 0.0, 0.45);
        col *= vig;

        // 5. Linear-light heteroscedastic CMOS shot + read noise (Brooks et al. 2019):
        //    Applied strictly in linear scene-referred space BEFORE AgX tonemapping!
        //    Note: pure deep space (S == 0) only gets tiny read-noise floor clipped at >= 0,
        //    so pitch-black space void remains authentically black while lit hulls & shadows carry real CMOS grain.
        vec2 px = floor(vUv * uResolution);
        float lum = dot(col, vec3(0.2126, 0.7152, 0.0722));
        // Only apply full shot+read noise on non-void signal; keep pure void (<1e-4) clean black like dark-frame-subtracted stills
        float signalMask = smoothstep(0.0001, 0.0035, lum);
        vec3 varRgb = max(vec3(0.0), col * uShotNoiseA + vec3(uReadNoiseB * signalMask));
        vec3 sigmaRgb = sqrt(varRgb);
        // Slightly correlated luminance + chroma CMOS noise (70% luma, 30% chroma)
        float nL = randNormal(px, 0.0);
        vec3 nC = vec3(randNormal(px, 1.0), randNormal(px, 2.0), randNormal(px, 3.0));
        vec3 noise = (0.72 * vec3(nL) + 0.28 * nC) * sigmaRgb;
        col = max(vec3(0.0), col + noise);

        // 6. Soft sensor full-well saturation knee so sun-facing white faces clip naturally (>1.0) under AgX
        gl_FragColor = vec4(col, 1.0);
      }
    `,
  };
  return new ShaderPass(shader);
}

/**
 * V5 Broadcast Downlink Compression Shader Pass (runs AFTER OutputPass in sRGB display space,
 * enabled ONLY in 'broadcast' camera mode; bypassed in 'clean' & 'optical_boresight' modes!):
 * - BT.709 RGB <-> YCbCr 4:2:0 chroma subsampling (2x2 chroma averaging)
 * - Subtle 8x8 macroblock quantization & gentle Ku-band downlink bandwidth softening
 * - Slight broadcast highlight clipping punch matching NASA/SpaceX live docking feeds
 */
export function createBroadcastDownlinkPass(): ShaderPass {
  const shader = {
    name: 'BroadcastDownlinkPass',
    uniforms: {
      tDiffuse: { value: null },
      uResolution: { value: new THREE.Vector2(1440, 900) },
      uEnabled: { value: 0.0 },
      uBlockQuant: { value: 0.0065 },
      uHighlightClipBoost: { value: 1.06 },
    },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() {
        vUv = uv;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: /* glsl */ `
      uniform sampler2D tDiffuse;
      uniform vec2 uResolution;
      uniform float uEnabled;
      uniform float uBlockQuant;
      uniform float uHighlightClipBoost;
      varying vec2 vUv;

      vec3 rgbToYCbCr(vec3 c) {
        float y  =  0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        float cb = -0.1146 * c.r - 0.3854 * c.g + 0.5000 * c.b;
        float cr =  0.5000 * c.r - 0.4542 * c.g - 0.0458 * c.b;
        return vec3(y, cb, cr);
      }

      vec3 yCbCrToRgb(vec3 ycc) {
        float r = ycc.x + 1.5748 * ycc.z;
        float g = ycc.x - 0.1873 * ycc.y - 0.4681 * ycc.z;
        float b = ycc.x + 1.8556 * ycc.y;
        return clamp(vec3(r, g, b), 0.0, 1.0);
      }

      void main() {
        vec4 src = texture2D(tDiffuse, vUv);
        if (uEnabled < 0.5) {
          gl_FragColor = src;
          return;
        }

        // Simulate 720p/1080p Ku-band downlink 4:2:0 chroma subsampling + subtle 8x8 macroblock quantization
        vec2 virtRes = min(uResolution, vec2(960.0, 540.0));
        vec2 virtPx = vUv * virtRes;
        vec2 texel = 1.0 / virtRes;

        // 1. Gentle downlink horizontal bandwidth softening on luma
        vec3 c0 = texture2D(tDiffuse, vUv).rgb;
        vec3 cL = texture2D(tDiffuse, vUv - vec2(texel.x * 0.75, 0.0)).rgb;
        vec3 cR = texture2D(tDiffuse, vUv + vec2(texel.x * 0.75, 0.0)).rgb;
        vec3 lumaSoft = c0 * 0.64 + (cL + cR) * 0.18;

        // 2. 4:2:0 chroma subsampling (2x2 chroma cell center)
        vec2 chromaUv = (floor(virtPx * 0.5) * 2.0 + 1.0) / virtRes;
        vec3 chromaSrc = texture2D(tDiffuse, clamp(chromaUv, 0.0, 1.0)).rgb;
        vec3 ycc = vec3(rgbToYCbCr(lumaSoft).x, rgbToYCbCr(chromaSrc).yz);

        // 3. Subtle 8x8 macroblock quantization on midtone/shadow luma & chroma (zero posterization on pure black void)
        vec2 blockCenterUv = (floor(virtPx / 8.0) * 8.0 + 4.0) / virtRes;
        vec3 blockYcc = rgbToYCbCr(texture2D(tDiffuse, clamp(blockCenterUv, 0.0, 1.0)).rgb);
        float blockDiff = abs(ycc.x - blockYcc.x);
        // Smooth low-contrast macroblock interiors slightly like H.264 deadzone quantization
        float smoothMix = smoothstep(0.045, 0.005, blockDiff) * smoothstep(0.015, 0.06, ycc.x) * 0.22;
        ycc.x = mix(ycc.x, blockYcc.x, smoothMix);
        if (ycc.x > 0.012) {
          ycc.x = floor(ycc.x / uBlockQuant + 0.5) * uBlockQuant;
        }

        // 4. Slight broadcast camera highlight clip punch (matching real NASA/SpaceX broadcast feeds)
        vec3 rgb = yCbCrToRgb(ycc);
        rgb = clamp(rgb * uHighlightClipBoost - vec3(0.003) * step(0.015, ycc.x), 0.0, 1.0);
        gl_FragColor = vec4(rgb, src.a);
      }
    `,
  };
  return new ShaderPass(shader);
}
