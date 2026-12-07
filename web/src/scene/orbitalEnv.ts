import * as THREE from 'three';

export interface OrbitalEnvironmentHandle {
  texture: THREE.Texture;
  dispose: () => void;
}

/**
 * Minimal LEO PMREM environment map calibrated for real NASA/SpaceX orbital photography:
 * - Pure black deep-space zenith (#000000) so shadowed faces never wash out
 * - Subtle dark-cerulean nadir Earthshine bounce (#2658A6 -> #5C8CDB)
 * - Pinpoint high-dynamic-range AM0 solar disc so brushed aluminum, titanium, and bronze SAWs gleam
 */
export function buildOrbitalEnvironment(
  renderer: THREE.WebGLRenderer,
  sunDirection: THREE.Vector3,
): OrbitalEnvironmentHandle {
  const pmrem = new THREE.PMREMGenerator(renderer);
  pmrem.compileEquirectangularShader();

  const envScene = new THREE.Scene();
  const sunDir = sunDirection.clone().normalize();

  const skyGeo = new THREE.SphereGeometry(60, 48, 32);
  const skyMat = new THREE.ShaderMaterial({
    side: THREE.BackSide,
    depthWrite: false,
    uniforms: {
      uSunDir: { value: sunDir },
    },
    vertexShader: /* glsl */ `
      varying vec3 vWorldDir;
      void main() {
        vWorldDir = normalize(position);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uSunDir;
      varying vec3 vWorldDir;

      void main() {
        vec3 d = normalize(vWorldDir);

        // Pure pitch-black deep space zenith
        vec3 col = vec3(0.0);

        // Cool cerulean Earthshine hemisphere below nadir (-Y)
        float nadir = smoothstep(0.06, -0.45, d.y);
        vec3 earthBounce = mix(vec3(0.14, 0.34, 0.68), vec3(0.36, 0.56, 0.86), smoothstep(-0.1, -0.85, d.y));
        col += earthBounce * nadir * 0.95;

        // Subtle Rayleigh horizon band
        float horizonGlow = exp(-pow((d.y + 0.03) * 10.0, 2.0));
        col += vec3(0.16, 0.46, 0.70) * horizonGlow * 0.38;

        // Crisp unfiltered AM0 solar specular disc (5778 K) for metallic glints
        float sunCos = clamp(dot(d, uSunDir), 1e-4, 1.0);
        col += vec3(1.0, 0.99, 0.96) * pow(sunCos, 180.0) * 10.0;
        col += vec3(1.0, 0.995, 0.98) * smoothstep(0.9975, 0.9995, sunCos) * 26.0;

        gl_FragColor = vec4(clamp(col, 0.0, 28.0), 1.0);
      }
    `,
  });

  const skyMesh = new THREE.Mesh(skyGeo, skyMat);
  envScene.add(skyMesh);

  const envRT = pmrem.fromScene(envScene, 0.025);
  skyGeo.dispose();
  skyMat.dispose();
  pmrem.dispose();

  return {
    texture: envRT.texture,
    dispose: () => {
      envRT.dispose();
    },
  };
}

interface EarthTextures {
  day: THREE.Texture;
  clouds: THREE.Texture;
  specular: THREE.Texture;
  night: THREE.Texture;
}

let cachedEarthTexturesPromise: Promise<EarthTextures> | null = null;

function loadTextureAsync(
  loader: THREE.TextureLoader,
  url: string,
  colorSpace: THREE.ColorSpace,
): Promise<THREE.Texture> {
  return new Promise((resolve, reject) => {
    loader.load(
      url,
      (tex) => {
        tex.colorSpace = colorSpace;
        tex.wrapS = THREE.RepeatWrapping;
        tex.wrapT = THREE.ClampToEdgeWrapping;
        tex.anisotropy = 8;
        tex.needsUpdate = true;
        resolve(tex);
      },
      undefined,
      (err) => reject(err instanceof Error ? err : new Error(`Failed to load ${url}: ${String(err)}`)),
    );
  });
}

/**
 * Loads the 4K NASA Visible Earth Blue Marble + MODIS Clouds + Specular + Night textures
 * once per browser session so Compare viewports share GPU assets with zero re-fetching.
 */
export function loadNasaEarthTextures(): Promise<EarthTextures> {
  if (!cachedEarthTexturesPromise) {
    const loader = new THREE.TextureLoader();
    cachedEarthTexturesPromise = Promise.all([
      loadTextureAsync(loader, './textures/earth/earth_nasa_4k.webp', THREE.SRGBColorSpace),
      loadTextureAsync(loader, './textures/earth/earth_clouds_4k.webp', THREE.NoColorSpace),
      loadTextureAsync(loader, './textures/earth/earth_specular_4k.webp', THREE.NoColorSpace),
      loadTextureAsync(loader, './textures/earth/earth_night_4k.webp', THREE.SRGBColorSpace),
    ])
      .then(([day, clouds, specular, night]) => ({ day, clouds, specular, night }))
      .catch((err) => {
        cachedEarthTexturesPromise = null;
        throw err;
      });
  }
  return cachedEarthTexturesPromise.then(({ day, clouds, specular, night }) => {
    const cDay = day.clone(); cDay.needsUpdate = true;
    const cClouds = clouds.clone(); cClouds.needsUpdate = true;
    const cSpec = specular.clone(); cSpec.needsUpdate = true;
    const cNight = night.clone(); cNight.needsUpdate = true;
    return { day: cDay, clouds: cClouds, specular: cSpec, night: cNight };
  });
}

export interface EarthHorizonHandle {
  group: THREE.Group;
  ready: Promise<void>;
  updateSun: (sunDirWorld: THREE.Vector3, earthTrackRad: number, phaseOffsetRad: number) => void;
  dispose: () => void;
}

/**
 * Real 4K NASA Visible Earth curved nadir sphere with:
 * - Authentic NASA Blue Marble albedo, MODIS cloud deck, ocean specular glint, and night lights
 * - Razor-thin electric-blue Fresnel Rayleigh atmospheric limb (#2A75B1 -> #5C8CDB, pow 3.8)
 * - Radius 6000 m centered 6350 m below nadir -> 350 m clearance below corridor & 200 m keep-out sphere
 */
export function buildOrbitalEarthHorizon(sunDirection: THREE.Vector3): EarthHorizonHandle {
  const group = new THREE.Group();
  const sunDir = sunDirection.clone().normalize();

  // 1x1 dark sapphire fallback texture while 4K WebP images stream in (zero black flash)
  const fallbackData = new Uint8Array([14, 48, 108, 255]);
  const fallbackDay = new THREE.DataTexture(fallbackData, 1, 1);
  fallbackDay.colorSpace = THREE.SRGBColorSpace;
  fallbackDay.needsUpdate = true;

  const fallbackZero = new THREE.DataTexture(new Uint8Array([0, 0, 0, 255]), 1, 1);
  fallbackZero.needsUpdate = true;

  const earthRadius = 6000;
  const earthGeo = new THREE.SphereGeometry(earthRadius, 128, 80);

  const earthMat = new THREE.ShaderMaterial({
    depthWrite: true,
    depthTest: true,
    transparent: false,
    uniforms: {
      uSunDir: { value: sunDir },
      uDayMap: { value: fallbackDay as THREE.Texture },
      uCloudMap: { value: fallbackZero as THREE.Texture },
      uSpecMap: { value: fallbackZero as THREE.Texture },
      uNightMap: { value: fallbackZero as THREE.Texture },
    },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      varying vec3 vNormalWorld;
      varying vec3 vViewDir;

      void main() {
        vUv = uv;
        vec4 worldPos = modelMatrix * vec4(position, 1.0);
        vNormalWorld = normalize(mat3(modelMatrix) * normal);
        vViewDir = normalize(cameraPosition - worldPos.xyz);
        gl_Position = projectionMatrix * viewMatrix * worldPos;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uSunDir;
      uniform sampler2D uDayMap;
      uniform sampler2D uCloudMap;
      uniform sampler2D uSpecMap;
      uniform sampler2D uNightMap;

      varying vec2 vUv;
      varying vec3 vNormalWorld;
      varying vec3 vViewDir;

      float hash21(vec2 p) {
        p = fract(p * vec2(123.34, 456.21));
        p += dot(p, p + 45.32);
        return fract(p.x * p.y);
      }

      float vnoise(vec2 p) {
        vec2 i = floor(p);
        vec2 f = fract(p);
        f = f * f * (3.0 - 2.0 * f);
        float a = hash21(i);
        float b = hash21(i + vec2(1.0, 0.0));
        float c = hash21(i + vec2(0.0, 1.0));
        float d = hash21(i + vec2(1.0, 1.0));
        return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
      }

      float fbmDetail(vec2 p) {
        float v = 0.0;
        float a = 0.5;
        for (int i = 0; i < 4; i++) {
          v += a * vnoise(p);
          p = p * 2.08 + vec2(17.1, 31.7);
          a *= 0.5;
        }
        return v;
      }

      void main() {
        vec3 N = normalize(vNormalWorld);
        vec3 V = normalize(vViewDir);
        vec3 L = normalize(uSunDir);

        float ndotl = dot(N, L);
        float day = smoothstep(-0.14, 0.28, ndotl);
        float ndotv = clamp(dot(N, V), 0.0, 1.0);

        // Real 4K NASA Blue Marble surface + MODIS clouds + ocean specular mask
        vec3 dayCol = texture2D(uDayMap, vUv).rgb;
        float rawCloud = texture2D(uCloudMap, vUv).r;
        float oceanMask = texture2D(uSpecMap, vUv).r;
        vec3 nightCol = texture2D(uNightMap, vUv).rgb;

        // Subtle high-frequency cloud wisp sharpening at close orbital altitude
        float detail = fbmDetail(vUv * vec2(420.0, 210.0));
        float cloudAlpha = clamp(smoothstep(0.08, 0.86, rawCloud + (detail - 0.5) * 0.22 * rawCloud) * 1.08, 0.0, 1.0);

        // Enrich sunlit orbital ocean sapphire contrast while preserving natural landmass tones
        vec3 oceanTint = dayCol * vec3(0.76, 0.94, 1.24);
        vec3 enrichedSurface = mix(dayCol * 1.06, oceanTint, oceanMask * 0.65);
        vec3 cloudCol = vec3(0.96, 0.98, 1.0) * (0.90 + 0.14 * detail);
        vec3 surface = mix(enrichedSurface, cloudCol, cloudAlpha * 0.94);

        // Sun specular glint over cloud-free ocean water (safe positive pow base prevents HalfFloat NaN)
        vec3 H = normalize(L + V);
        float ndoth = clamp(dot(N, H), 1e-4, 1.0);
        float oceanSpec = pow(ndoth, 64.0) * oceanMask * (1.0 - cloudAlpha) * 0.58;

        // Subtle warm Rayleigh sunset tint right across Earth's terminator zone
        float twilight = exp(-pow((ndotl + 0.02) * 7.5, 2.0));
        vec3 dayTint = mix(vec3(1.0), vec3(1.18, 0.78, 0.52), twilight * 0.68);

        // Lit day hemisphere + authentic NASA night city lights on pitch-black night Earth
        vec3 litEarth = surface * dayTint * (0.00015 + 1.08 * day) + vec3(0.88, 0.93, 1.0) * oceanSpec * day;
        float nightMask = smoothstep(0.06, -0.18, ndotl);
        litEarth += nightCol * nightMask * (1.0 - cloudAlpha * 0.58) * 0.16;

        // Razor-thin Rayleigh atmospheric limb (#2A75B1 -> #5C8CDB in day, warm amber at terminator, razor-thin airglow in night)
        float oneMinusV = clamp(1.0 - ndotv, 1e-4, 1.0);
        float fresnel = pow(oneMinusV, 4.4);
        float nightAirglowBand = pow(oneMinusV, 11.0);
        vec3 atmoDeep = vec3(0.145, 0.439, 0.745);
        vec3 atmoBright = vec3(0.380, 0.625, 0.955);
        vec3 atmoSunset = vec3(0.95, 0.46, 0.16);
        vec3 atmoAirglow = vec3(0.14, 0.26, 0.18); // faint real ISS green-amber 95 km airglow thread in deep night
        vec3 limbDay = mix(atmoDeep, atmoBright, pow(oneMinusV, 6.5));
        vec3 limbCol = mix(limbDay, atmoSunset, twilight * 0.80);
        vec3 finalLimb = limbCol * (1.18 * day + 0.52 * twilight);
        float limbMix = clamp(fresnel * 1.15 * clamp(day + twilight, 0.0, 1.0), 0.0, 0.95);

        vec3 finalCol = mix(litEarth, finalLimb, limbMix) + atmoAirglow * nightAirglowBand * nightMask * 0.018;
        gl_FragColor = vec4(clamp(finalCol, 0.0, 4.0), 1.0);
      }
    `,
  });

  const earthMesh = new THREE.Mesh(earthGeo, earthMat);
  // Orient a scenic sunlit ocean + swirling cloud band + coastal continent directly beneath the approach axis
  earthMesh.rotation.set(0.38, -2.05, 0.14);
  earthMesh.renderOrder = -12;
  earthMesh.castShadow = false;
  earthMesh.receiveShadow = false;
  earthMesh.frustumCulled = false;
  group.add(earthMesh);

  // Razor-thin outer Rayleigh atmospheric glow shell right along the curved limb
  const haloGeo = new THREE.SphereGeometry(earthRadius * 1.0068, 128, 64);
  const haloMat = new THREE.ShaderMaterial({
    side: THREE.BackSide,
    transparent: true,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
    uniforms: {
      uSunDir: { value: sunDir },
    },
    vertexShader: /* glsl */ `
      varying vec3 vNormalWorld;
      varying vec3 vViewDir;
      void main() {
        vec4 worldPos = modelMatrix * vec4(position, 1.0);
        vNormalWorld = normalize(mat3(modelMatrix) * normal);
        vViewDir = normalize(cameraPosition - worldPos.xyz);
        gl_Position = projectionMatrix * viewMatrix * worldPos;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uSunDir;
      varying vec3 vNormalWorld;
      varying vec3 vViewDir;
      void main() {
        float grazing = clamp(1.0 - abs(dot(normalize(vNormalWorld), normalize(vViewDir))), 1e-4, 1.0);
        float rim = pow(grazing, 7.5);
        float ndotl = dot(normalize(vNormalWorld), normalize(uSunDir));
        float day = smoothstep(-0.22, 0.32, ndotl);
        float twilight = exp(-pow((ndotl + 0.03) * 6.5, 2.0));
        float nightMask = smoothstep(0.05, -0.22, ndotl);
        vec3 colDay = mix(vec3(0.145, 0.459, 0.785), vec3(0.420, 0.690, 1.0), pow(grazing, 2.2));
        vec3 colSunset = vec3(0.96, 0.46, 0.16);
        vec3 col = mix(colDay, colSunset, twilight * 0.78);
        vec3 glow = col * rim * (1.15 * day + 0.72 * twilight) + vec3(0.14, 0.26, 0.18) * pow(grazing, 11.0) * nightMask * 0.016;
        gl_FragColor = vec4(clamp(glow, 0.0, 2.4), clamp(rim * (0.78 * max(day, twilight) + 0.04 * nightMask), 0.0, 1.0));
      }
    `,
  });

  const haloMesh = new THREE.Mesh(haloGeo, haloMat);
  haloMesh.renderOrder = -11;
  haloMesh.castShadow = false;
  haloMesh.receiveShadow = false;
  haloMesh.frustumCulled = false;
  group.add(haloMesh);

  let disposed = false;
  const ready = loadNasaEarthTextures()
    .then((tex) => {
      if (disposed) return;
      earthMat.uniforms.uDayMap.value = tex.day;
      earthMat.uniforms.uCloudMap.value = tex.clouds;
      earthMat.uniforms.uSpecMap.value = tex.specular;
      earthMat.uniforms.uNightMap.value = tex.night;
      earthMat.needsUpdate = true;
    })
    .catch((err) => {
      console.warn('NASA 4K Earth texture load fallback:', err);
    });

  const baseEarthEuler = new THREE.Euler(0.38, -2.05, 0.14);
  const baseQuat = new THREE.Quaternion().setFromEuler(baseEarthEuler);
  const trackAxis = new THREE.Vector3(0, 0, 1);
  const trackQuat = new THREE.Quaternion();

  const updateSun = (sunDirWorld: THREE.Vector3, earthTrackRad: number, phaseOffsetRad: number) => {
    earthMat.uniforms.uSunDir.value.copy(sunDirWorld).normalize();
    haloMat.uniforms.uSunDir.value.copy(sunDirWorld).normalize();
    // Rotate Earth around orbit normal (+Z) at exact LVLH mean motion n = 0.0646 deg/s
    // (ground moves opposite +X V-bar velocity, i.e. positive rotation around +Z puts +Y moving toward -X!)
    trackQuat.setFromAxisAngle(trackAxis, earthTrackRad + phaseOffsetRad * 0.35);
    earthMesh.quaternion.copy(trackQuat).multiply(baseQuat);
  };

  return {
    group,
    ready,
    updateSun,
    dispose: () => {
      disposed = true;
      earthGeo.dispose();
      earthMat.dispose();
      haloGeo.dispose();
      haloMat.dispose();
      fallbackDay.dispose();
      fallbackZero.dispose();
      // Do NOT dispose shared cached 4K NASA Earth textures
    },
  };
}
