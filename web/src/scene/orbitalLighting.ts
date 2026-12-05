import * as THREE from 'three';

/**
 * ISS LVLH mean motion (Correction C3):
 *   T_orbit = 92.9 min = 5574 s  =>  n = 360 deg / 5574 s = 0.0645856 deg/s = 0.00112723 rad/s.
 */
export const ISS_ORBIT_PERIOD_S = 92.9 * 60;
export const ISS_MEAN_MOTION_RAD_S = (Math.PI * 2) / ISS_ORBIT_PERIOD_S;
export const ISS_MEAN_MOTION_DEG_S = 360 / ISS_ORBIT_PERIOD_S;

/**
 * Cylindrical Earth-shadow geometry at nominal ISS altitude h = 418 km (R_E = 6371 km, r = 6789 km):
 *   sin(theta_crit) = R_E / r = 0.93843  =>  s_y_crit = -sqrt(1 - (R_E/r)^2) = -0.34546
 * At beta = 0 deg, eclipse fraction = (180 - arccos(-0.34546)) / 180 = 38.77%.
 */
const EARTH_RADIUS_KM = 6371.0;
const ISS_ORBIT_RADIUS_KM = 6789.0;
const SIN_ECLIPSE = EARTH_RADIUS_KM / ISS_ORBIT_RADIUS_KM;
const ECLIPSE_SY_CENTER = -Math.sqrt(1 - SIN_ECLIPSE * SIN_ECLIPSE); // -0.34546
// Solar angular radius (0.267 deg) + ~35 km atmospheric refraction shell => smooth penumbra band
const PENUMBRA_HALF_WIDTH = 0.022;

export type OrbitalPhaseMode = 'auto' | 'day' | 'terminator' | 'night';

export interface OrbitalLightingState {
  /** Sun unit direction in Three.js Y-up docking frame (+X V-bar, +Y zenith, +Z orbit normal) */
  sunDir: THREE.Vector3;
  /** Direct AM0 sun transmittance through Earth shadow / tangent atmosphere [0..1] */
  sunTransmittance: number;
  /** Spectral sun color (pure AM0 5778 K white in day, Rayleigh-reddened at atmospheric limb) */
  sunColor: THREE.Color;
  /** Nadir Earthshine scalar [0..1] (0 in deep umbra night) */
  earthshineFactor: number;
  /** Nadir Earthshine color (cerulean daylight -> deep twilight indigo) */
  earthshineColor: THREE.Color;
  /** Environment IBL intensity scale (0 in deep umbra so ZERO fake ambient fill in night!) */
  iblScale: number;
  /** Active orbital anomaly nu (degrees) = nu0 + n * simTimeS */
  orbitalAnomalyDeg: number;
  /** Sun elevation above local horizontal (degrees) */
  sunElevationDeg: number;
  /** Earth sphere rotation around orbit normal (radians) matching exact n */
  earthTrackRad: number;
  /** Human-readable lighting regime */
  regime: 'DAYLIGHT' | 'TERMINATOR' | 'ECLIPSE NIGHT';
  /** True when inside cylindrical Earth umbra (sunTransmittance < 0.01) */
  inEclipse: boolean;
}

const AM0_WHITE = new THREE.Color(0xfffdf8);
const TERMINATOR_AMBER = new THREE.Color(0xffa458);
const TERMINATOR_DEEP = new THREE.Color(0xd95d2b);
const EARTHSHINE_DAY = new THREE.Color(0x5c8cdb);
const EARTHSHINE_TWILIGHT = new THREE.Color(0x2d4e8a);

function smoothstep(edge0: number, edge1: number, x: number): number {
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

/**
 * Computes deterministic LVLH orbital lighting from replay simulation time (simTimeS = tick * dt_s).
 * NEVER uses wall-clock time; purely a function of (simTimeS, phaseMode, betaDeg).
 */
export function computeOrbitalLighting(
  simTimeS: number,
  phaseMode: OrbitalPhaseMode,
  betaDeg: number,
  out?: OrbitalLightingState,
): OrbitalLightingState {
  const state: OrbitalLightingState = out ?? {
    sunDir: new THREE.Vector3(),
    sunTransmittance: 1,
    sunColor: new THREE.Color(),
    earthshineFactor: 1,
    earthshineColor: new THREE.Color(),
    iblScale: 1,
    orbitalAnomalyDeg: 0,
    sunElevationDeg: 0,
    earthTrackRad: 0,
    regime: 'DAYLIGHT',
    inEclipse: false,
  };

  // Clamp orbital beta angle to physical ISS inclination + obliquity range [-52, +52] deg
  // (plus effective beta = 0 override in 'night' so deep umbra is guaranteed regardless of user beta)
  const effectiveBetaDeg =
    phaseMode === 'night'
      ? Math.max(-22, Math.min(22, betaDeg))
      : phaseMode === 'terminator'
        ? Math.max(-28, Math.min(28, betaDeg))
        : Math.max(-52, Math.min(52, betaDeg));
  const betaRad = THREE.MathUtils.degToRad(effectiveBetaDeg);

  // Base orbital anomaly nu0 (0 deg = subsolar zenith noon, ~110 deg = sunset eclipse entry, 180 deg = midnight)
  // Auto Orbit sweeps deterministically at exact ISS n = 0.0646 deg/s starting from high sunlit approach.
  const nu0Deg =
    phaseMode === 'auto'
      ? 34.0
      : phaseMode === 'day'
        ? 26.0
        : phaseMode === 'terminator'
          ? 83.0
          : 162.0;

  const deltaRad = simTimeS * ISS_MEAN_MOTION_RAD_S;
  const nuRad = THREE.MathUtils.degToRad(nu0Deg) + deltaRad;
  const nuDegNorm = ((THREE.MathUtils.radToDeg(nuRad) % 360) + 360) % 360;

  // LVLH sun direction in Three.js Y-up docking frame:
  //   +X = V-bar forward, +Y = zenith (-Z_lvlh), +Z = orbit normal
  //   nu = 0   => (0, cos(beta), sin(beta)) [subsolar noon]
  //   nu = 90  => (-cos(beta), 0, sin(beta)) [sun ahead/aft on horizon]
  //   nu = 180 => (0, -cos(beta), sin(beta)) [orbital midnight behind nadir Earth]
  const cosB = Math.cos(betaRad);
  const sinB = Math.sin(betaRad);
  const sx = -cosB * Math.sin(nuRad);
  const sy = cosB * Math.cos(nuRad);
  const sz = sinB;
  state.sunDir.set(sx, sy, sz).normalize();

  // Cylindrical shadow + penumbra transmittance
  const syUmbra = ECLIPSE_SY_CENTER - PENUMBRA_HALF_WIDTH;
  const syFull = ECLIPSE_SY_CENTER + PENUMBRA_HALF_WIDTH;
  const sunTrans = smoothstep(syUmbra, syFull, state.sunDir.y);
  state.sunTransmittance = sunTrans;
  state.inEclipse = sunTrans < 0.01;

  // Subtle realistic Rayleigh limb reddening ONLY as sun grazes Earth's tangent atmosphere
  const limbRed = 1.0 - smoothstep(ECLIPSE_SY_CENTER - 0.01, ECLIPSE_SY_CENTER + 0.085, state.sunDir.y);
  state.sunColor.copy(AM0_WHITE);
  if (limbRed > 0.001) {
    state.sunColor.lerp(TERMINATOR_AMBER, Math.min(1, limbRed * 0.85));
    if (limbRed > 0.65) {
      state.sunColor.lerp(TERMINATOR_DEEP, (limbRed - 0.65) / 0.35 * 0.55);
    }
  }

  // Nadir Earthshine scales with sub-satellite solar elevation (0 in deep umbra night!)
  const earthDay = smoothstep(-0.26, 0.24, state.sunDir.y);
  state.earthshineFactor = earthDay;
  state.earthshineColor.copy(EARTHSHINE_TWILIGHT).lerp(EARTHSHINE_DAY, smoothstep(-0.1, 0.35, state.sunDir.y));

  // IBL environment bounce drops cleanly to 0.0 in deep eclipse night (ZERO fake ambient fill!)
  state.iblScale = Math.max(sunTrans * 0.88, earthDay * 0.72);

  state.orbitalAnomalyDeg = nuDegNorm;
  state.sunElevationDeg = THREE.MathUtils.radToDeg(Math.asin(Math.max(-1, Math.min(1, state.sunDir.y))));
  // Earth ground track sweeps opposite +X V-bar velocity at exact orbital mean motion n
  state.earthTrackRad = deltaRad;

  if (state.inEclipse) {
    state.regime = 'ECLIPSE NIGHT';
  } else if (sunTrans < 0.96 || state.sunDir.y < ECLIPSE_SY_CENTER + 0.14) {
    state.regime = 'TERMINATOR';
  } else {
    state.regime = 'DAYLIGHT';
  }

  return state;
}
