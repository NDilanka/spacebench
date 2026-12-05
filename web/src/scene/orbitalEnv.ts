import * as THREE from 'three';

export interface OrbitalEnvironmentHandle {
  texture: THREE.Texture;
  dispose: () => void;
}

/**
 * Generates a procedural orbital Low-Earth-Orbit IBL environment map via PMREMGenerator:
 * - Deep black space zenith with faint starlight floor so dark crevices remain readable
 * - Brilliant solar key disc aligned with the directional Sun light (specular pop on titanium & glass)
 * - Cool sapphire-cyan Earthshine hemisphere below (realistic Earth albedo bounce on underside MLI & TPS)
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

        // Deep space upper hemisphere (very low ambient floor so shadowed crevices stay crisp)
        vec3 col = vec3(0.025, 0.032, 0.055);

        // Earthshine lower hemisphere (-Y nadir): soft sapphire-blue ocean + cloud albedo bounce
        float nadir = smoothstep(0.12, -0.45, d.y);
        vec3 earthAlbedo = mix(vec3(0.18, 0.42, 0.78), vec3(0.42, 0.68, 0.96), smoothstep(-0.1, -0.85, d.y));
        // Subtle sunlit boost on the sun-facing side of the Earth disc
        float earthSunSide = 0.65 + 0.55 * max(0.0, dot(normalize(vec3(d.x, -0.2, d.z)), uSunDir));
        col += earthAlbedo * nadir * 1.15 * earthSunSide;

        // Crisp Rayleigh cyan horizon band right along the equatorial limb
        float horizonGlow = exp(-pow((d.y + 0.04) * 7.5, 2.0));
        col += vec3(0.24, 0.56, 0.98) * horizonGlow * 0.65;

        // Subtle SpaceBench violet-cool rim accent opposite the sun for metallic edge separation
        float rim = pow(max(0.0, dot(d, normalize(vec3(-0.6, 0.25, -0.7)))), 4.0);
        col += vec3(0.22, 0.16, 0.42) * rim * 0.45;

        // Bright solar corona + intense sun disc for realistic metallic & solar-glass specular reflections
        float sunCos = max(0.0, dot(d, uSunDir));
        col += vec3(1.0, 0.96, 0.88) * pow(sunCos, 16.0) * 0.9;
        col += vec3(1.0, 0.98, 0.94) * pow(sunCos, 220.0) * 14.0;
        col += vec3(1.0, 1.0, 0.98) * smoothstep(0.9965, 0.9992, sunCos) * 28.0;

        gl_FragColor = vec4(col, 1.0);
      }
    `,
  });

  const skyMesh = new THREE.Mesh(skyGeo, skyMat);
  envScene.add(skyMesh);

  const envRT = pmrem.fromScene(envScene, 0.032);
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

export interface EarthHorizonHandle {
  group: THREE.Group;
  dispose: () => void;
}

/**
 * Builds a majestic, non-intrusive curved orbital Earth limb far below/behind the docking corridor.
 * Uses procedural multi-octave fBM continents, deep royal-sapphire oceans, swirling white cloud bands,
 * and a Fresnel Rayleigh cyan-blue atmospheric glow — rendered with depthWrite=false and renderOrder=-10
 * so it never interferes with corridor lines, hold gates, or spacecraft depth sorting.
 */
export function buildOrbitalEarthHorizon(sunDirection: THREE.Vector3): EarthHorizonHandle {
  const group = new THREE.Group();
  const sunDir = sunDirection.clone().normalize();

  const earthRadius = 8500;
  const earthGeo = new THREE.SphereGeometry(earthRadius, 112, 72);

  const earthMat = new THREE.ShaderMaterial({
    depthWrite: false,
    depthTest: true,
    transparent: true,
    uniforms: {
      uSunDir: { value: sunDir },
    },
    vertexShader: /* glsl */ `
      varying vec3 vNormalWorld;
      varying vec3 vObjPos;
      varying vec3 vViewDir;

      void main() {
        vObjPos = normalize(position);
        vec4 worldPos = modelMatrix * vec4(position, 1.0);
        vNormalWorld = normalize(mat3(modelMatrix) * normal);
        vViewDir = normalize(cameraPosition - worldPos.xyz);
        gl_Position = projectionMatrix * viewMatrix * worldPos;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uSunDir;
      varying vec3 vNormalWorld;
      varying vec3 vObjPos;
      varying vec3 vViewDir;

      float hash(vec3 p) {
        p = fract(p * 0.3183099 + vec3(0.1, 0.2, 0.3));
        p *= 17.0;
        return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
      }

      float noise(vec3 x) {
        vec3 i = floor(x);
        vec3 f = fract(x);
        f = f * f * (3.0 - 2.0 * f);
        return mix(
          mix(
            mix(hash(i + vec3(0,0,0)), hash(i + vec3(1,0,0)), f.x),
            mix(hash(i + vec3(0,1,0)), hash(i + vec3(1,1,0)), f.x),
            f.y
          ),
          mix(
            mix(hash(i + vec3(0,0,1)), hash(i + vec3(1,0,1)), f.x),
            mix(hash(i + vec3(0,1,1)), hash(i + vec3(1,1,1)), f.x),
            f.y
          ),
          f.z
        );
      }

      float fbm(vec3 p) {
        float v = 0.0;
        float a = 0.52;
        for (int i = 0; i < 6; i++) {
          v += a * noise(p);
          p = p * 2.06 + vec3(13.1, 7.7, 5.3);
          a *= 0.5;
        }
        return v;
      }

      void main() {
        vec3 N = normalize(vNormalWorld);
        vec3 V = normalize(vViewDir);
        vec3 L = normalize(uSunDir);

        float ndotl = dot(N, L);
        float day = smoothstep(-0.22, 0.45, ndotl);
        float ndotv = clamp(dot(N, V), 0.0, 1.0);

        // Scaled for realistic LEO horizon arc (~16 deg visible cap -> detailed cloud bands & ocean)
        vec3 p = vObjPos * 24.0 + vec3(2.1, 0.8, -1.3);
        float continentMask = smoothstep(0.57, 0.65, fbm(p * 0.55));

        vec3 warp = vec3(
          fbm(p * 0.95 + vec3(0.0, 3.2, 1.1)),
          fbm(p * 0.95 + vec3(4.1, 0.0, 2.7)),
          fbm(p * 0.95 + vec3(2.3, 5.4, 0.0))
        );
        // Swirling jet-stream weather systems & cumulus cloud streets
        vec3 cloudCoord = vec3(p.x * 0.85, p.y * 1.4, p.z * 1.55) + (warp - 0.5) * 3.4;
        float cloudBase = fbm(cloudCoord);
        float cloudWisps = fbm(cloudCoord * 2.4 + vec3(5.2, -1.7, 3.1));
        float clouds = smoothstep(0.45, 0.72, cloudBase * 0.72 + cloudWisps * 0.34);

        // Rich royal-sapphire LEO ocean (kept deep so white Dragon, gold ISS & corridor pop cleanly)
        vec3 deepOcean = vec3(0.008, 0.042, 0.145);
        vec3 midOcean = vec3(0.022, 0.11, 0.28);
        vec3 oceanCol = mix(deepOcean, midOcean, smoothstep(0.32, 0.68, warp.x));

        vec3 landCol = mix(vec3(0.08, 0.11, 0.08), vec3(0.18, 0.14, 0.09), smoothstep(0.5, 0.82, warp.y));
        vec3 surface = mix(oceanCol, landCol, continentMask * 0.75);

        // Crisp swirling cloud decks with subtle atmospheric depth
        vec3 cloudCol = vec3(0.76, 0.83, 0.92);
        vec3 litSurface = mix(surface, cloudCol, clouds * 0.82) * (0.06 + 0.84 * day);

        // Tight Rayleigh cyan-blue limb scattering right along the curved horizon edge
        float fresnel = pow(1.0 - ndotv, 4.2);
        vec3 atmoBlue = vec3(0.16, 0.48, 0.96);
        vec3 atmoCyan = vec3(0.52, 0.82, 1.0);
        vec3 limbGlow = mix(atmoBlue, atmoCyan, pow(1.0 - ndotv, 7.0));

        vec3 finalCol = mix(litSurface, limbGlow * (0.30 + 0.75 * day), clamp(fresnel * 1.15, 0.0, 0.92));
        gl_FragColor = vec4(finalCol, 1.0);
      }
    `,
  });

  const earthMesh = new THREE.Mesh(earthGeo, earthMat);
  earthMesh.renderOrder = -12;
  earthMesh.castShadow = false;
  earthMesh.receiveShadow = false;
  earthMesh.frustumCulled = false;
  group.add(earthMesh);

  // Subtle translucent outer atmospheric halo shell for a luminous Rayleigh limb edge
  const haloGeo = new THREE.SphereGeometry(earthRadius * 1.011, 96, 48);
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
        // BackSide normal points outward, so grazing angle is near dot(N, -V) -> 0
        float rim = pow(clamp(1.0 - abs(dot(normalize(vNormalWorld), normalize(vViewDir))), 0.0, 1.0), 4.2);
        float sunTerm = smoothstep(-0.35, 0.45, dot(normalize(vNormalWorld), normalize(uSunDir)));
        vec3 col = vec3(0.28, 0.66, 1.0) * rim * (0.28 + 0.72 * sunTerm);
        gl_FragColor = vec4(col, rim * 0.78);
      }
    `,
  });

  const haloMesh = new THREE.Mesh(haloGeo, haloMat);
  haloMesh.renderOrder = -11;
  haloMesh.castShadow = false;
  haloMesh.receiveShadow = false;
  haloMesh.frustumCulled = false;
  group.add(haloMesh);

  return {
    group,
    dispose: () => {
      earthGeo.dispose();
      earthMat.dispose();
      haloGeo.dispose();
      haloMat.dispose();
    },
  };
}
