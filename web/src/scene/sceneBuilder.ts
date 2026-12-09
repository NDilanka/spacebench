import * as THREE from 'three';
import type { Quat, SimulatedFlight, Vec3, WasmBrief } from '../types/replay';
import type { ClonedSpacecraftAssets } from './modelLoader';

/**
 * Right-handed orthonormal basis mapping SpaceBench Physics frame -> Three.js Y-up frame:
 *   (x_phys, y_phys, z_phys) -> (x_phys, z_phys, -y_phys), det = +1.
 */
export function physToThree(v: Vec3, target = new THREE.Vector3()): THREE.Vector3 {
  return target.set(v[0], v[2], -v[1]);
}

/**
 * Maps SpaceBench Hamilton quaternion [w, x, y, z] (body->inertial) into Three.js Quaternion
 * consistent with physToThree: similarity transform q_three = M * q_phys * M^T.
 */
export function quatPhysToThree(q: Quat, target = new THREE.Quaternion()): THREE.Quaternion {
  return target.set(q[1], q[3], -q[2], q[0]).normalize();
}

/**
 * Empirical vacuum Draco RCS plume core texture (NASA iss073e0814070 telemetry):
 * Bright incandescent warm ivory-white throat flash (#FFF8F0 -> #EADCCA) decaying rapidly ~1/r^2.
 */
function makeDracoCoreTexture(): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 64;
  canvas.height = 128;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    // CylinderGeometry UV v=0 is bottom (nozzle exit at y=0), v=1 is top (exhaust tip at y=height).
    // With CanvasTexture flipY=true, v=0 maps to canvas bottom (y=128) and v=1 maps to top (y=0).
    const grad = ctx.createLinearGradient(0, 128, 0, 0);
    grad.addColorStop(0.0, 'rgba(255, 254, 250, 1.0)');
    grad.addColorStop(0.18, 'rgba(255, 246, 235, 0.90)');
    grad.addColorStop(0.45, 'rgba(234, 220, 202, 0.42)');
    grad.addColorStop(0.76, 'rgba(190, 204, 222, 0.12)');
    grad.addColorStop(1.0, 'rgba(160, 175, 200, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 64, 128);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  return tex;
}

/**
 * Wide (~26 deg half-angle) translucent vacuum expansion vapor mist
 * (#EADCCA near throat -> cool slate #71737E / #B8D0F0 outer mist, zero hard edges).
 */
function makeDracoHaloTexture(): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 64;
  canvas.height = 128;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    const grad = ctx.createLinearGradient(0, 128, 0, 0);
    grad.addColorStop(0.0, 'rgba(244, 234, 222, 0.85)');
    grad.addColorStop(0.26, 'rgba(202, 218, 242, 0.48)');
    grad.addColorStop(0.62, 'rgba(130, 146, 172, 0.18)');
    grad.addColorStop(0.9, 'rgba(113, 120, 138, 0.04)');
    grad.addColorStop(1.0, 'rgba(113, 115, 126, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 64, 128);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  return tex;
}

/**
 * Radial incandescent nozzle-throat flash sprite (NASA iss073e0814070 cavity ignition glow).
 */
function makeDracoFlashTexture(): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 128;
  canvas.height = 128;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    const grad = ctx.createRadialGradient(64, 64, 2, 64, 64, 62);
    grad.addColorStop(0.0, 'rgba(255, 254, 250, 1.0)');
    grad.addColorStop(0.22, 'rgba(255, 244, 228, 0.82)');
    grad.addColorStop(0.55, 'rgba(210, 220, 238, 0.24)');
    grad.addColorStop(1.0, 'rgba(160, 180, 210, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 128, 128);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  return tex;
}

function makeLabelSprite(text: string, colorHex: string): THREE.Sprite {
  const canvas = document.createElement('canvas');
  canvas.width = 256;
  canvas.height = 64;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    ctx.clearRect(0, 0, 256, 64);
    ctx.fillStyle = 'rgba(10, 10, 9, 0.78)';
    ctx.strokeStyle = colorHex;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.roundRect(8, 10, 240, 44, 6);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = colorHex;
    ctx.font = '600 22px monospace';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(text, 128, 33);
  }
  const tex = new THREE.CanvasTexture(canvas);
  const mat = new THREE.SpriteMaterial({ map: tex, transparent: true, depthWrite: false });
  const sprite = new THREE.Sprite(mat);
  sprite.scale.set(3.2, 0.8, 1);
  return sprite;
}

export interface PlumeRig {
  group: THREE.Group;
  inner: THREE.Mesh;
  outer: THREE.Mesh;
  flash: THREE.Sprite;
  innerMat: THREE.MeshBasicMaterial;
  outerMat: THREE.MeshBasicMaterial;
  flashMat: THREE.SpriteMaterial;
}

export interface HoldGateRig {
  ring: THREE.Mesh;
  mat: THREE.MeshBasicMaterial;
  label: THREE.Sprite;
  rangeM: number;
  done: boolean;
}

export interface SpaceSceneRig {
  targetGroup: THREE.Group;
  chaserGroup: THREE.Group;
  plumes: PlumeRig[];
  corridorMesh: THREE.Mesh;
  corridorMat: THREE.ShaderMaterial;
  corridorWire: THREE.LineSegments;
  corridorWireMat: THREE.LineBasicMaterial;
  axisLine: THREE.Line;
  holdGates: HoldGateRig[];
  axesGroup: THREE.Group;
  velArrow: THREE.ArrowHelper;
  trailGhost: THREE.Line;
  trailActive: THREE.Line;
  trailActivePositions: Float32Array;
  trailActiveColors: Float32Array;
  keepOutGroup: THREE.Group;
  hullSphere: THREE.Mesh;
  idaFloodLight: THREE.SpotLight;
  dragonFloodLight: THREE.SpotLight;
  dracoPlumeLight: THREE.PointLight;
  setIblScale: (scale: number) => void;
  attachGlbModels: (clones: ClonedSpacecraftAssets) => void;
  dispose: () => void;
}

export function buildStarfield(): THREE.Points {
  const count = 2600;
  const positions = new Float32Array(count * 3);
  const colors = new Float32Array(count * 3);
  // Deterministic LCG for crisp repeatable starfield
  let s = 0x51a3f2d;
  const rand = () => {
    s = (Math.imul(1664525, s) + 1013904223) >>> 0;
    return s / 0xffffffff;
  };
  for (let i = 0; i < count; i++) {
    const u = rand() * 2 - 1;
    const phi = rand() * Math.PI * 2;
    const rad = 13500 + rand() * 3500;
    const sq = Math.sqrt(1 - u * u);
    positions[i * 3] = rad * sq * Math.cos(phi);
    positions[i * 3 + 1] = rad * u;
    positions[i * 3 + 2] = rad * sq * Math.sin(phi);
    const bright = 0.42 + rand() * 0.58;
    const tint = rand();
    colors[i * 3] = bright * (tint > 0.82 ? 0.82 : 1.0);
    colors[i * 3 + 1] = bright * (tint > 0.82 ? 0.90 : 0.98);
    colors[i * 3 + 2] = bright * (tint < 0.2 ? 0.84 : 1.0);
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(positions, 3));
  geo.setAttribute('color', new THREE.BufferAttribute(colors, 3));
  const mat = new THREE.PointsMaterial({
    size: 1.7,
    vertexColors: true,
    transparent: true,
    opacity: 0.78,
    sizeAttenuation: false,
    depthWrite: false,
  });
  const pts = new THREE.Points(geo, mat);
  pts.renderOrder = -20;
  pts.frustumCulled = false;
  return pts;
}

export function buildSpaceScene(scene: THREE.Scene, brief: WasmBrief, flight: SimulatedFlight): SpaceSceneRig {
  const disposables: Array<{ dispose: () => void }> = [];
  const track = <T extends { dispose: () => void }>(item: T): T => {
    disposables.push(item);
    return item;
  };

  let disposed = false;
  let attachedDragon: THREE.Group | null = null;
  let attachedIss: THREE.Group | null = null;

  // ---------- TARGET STATION GROUP (anchored at target.pos_i, target.quat_d_to_i) ----------
  const targetGroup = new THREE.Group();
  scene.add(targetGroup);

  const ringPos = physToThree(brief.geometry.target_ring_in_d_m);
  const ringRadius = brief.geometry.ring_capture_aperture_m;

  // Lightweight procedural fallback shown immediately while async GLB loads (swapped out cleanly)
  const fallbackTargetGroup = new THREE.Group();
  targetGroup.add(fallbackTargetGroup);

  const fallbackHullMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xd4d6d2,
      metalness: 0.5,
      roughness: 0.42,
    }),
  );
  const fallbackDarkMat = track(
    new THREE.MeshStandardMaterial({
      color: 0x3b3e42,
      metalness: 0.65,
      roughness: 0.35,
    }),
  );
  const fallbackNodeGeo = track(new THREE.CylinderGeometry(2.15, 2.15, 8.8, 24));
  fallbackNodeGeo.rotateZ(Math.PI / 2);
  const fallbackNode = new THREE.Mesh(fallbackNodeGeo, fallbackHullMat);
  fallbackNode.position.set(1.6, 0, 0);
  fallbackTargetGroup.add(fallbackNode);

  const fallbackPmaGeo = track(new THREE.CylinderGeometry(0.74, 1.48, 2.2, 20));
  fallbackPmaGeo.rotateZ(Math.PI / 2);
  const fallbackPma = new THREE.Mesh(fallbackPmaGeo, fallbackDarkMat);
  fallbackPma.position.set(-3.9, 0, 0);
  fallbackTargetGroup.add(fallbackPma);

  const fallbackRingGeo = track(new THREE.TorusGeometry(ringRadius, 0.085, 12, 32));
  fallbackRingGeo.rotateY(Math.PI / 2);
  const fallbackRing = new THREE.Mesh(fallbackRingGeo, fallbackHullMat);
  fallbackRing.position.copy(ringPos);
  fallbackTargetGroup.add(fallbackRing);

  // Subtle station hull exclusion sphere (4.5 m)
  const hullSphereGeo = track(new THREE.SphereGeometry(brief.geometry.station_hull_radius_m, 24, 16));
  const hullSphereMat = track(
    new THREE.MeshBasicMaterial({
      color: 0xff5a45,
      wireframe: true,
      transparent: true,
      opacity: 0.06,
      depthWrite: false,
    }),
  );
  const hullSphere = new THREE.Mesh(hullSphereGeo, hullSphereMat);
  targetGroup.add(hullSphere);

  // Subtle 200 m Keep-Out Sphere equatorial & meridian reference rings
  const keepOutGroup = new THREE.Group();
  const koRadius = brief.geometry.keep_out_sphere_radius_m;
  const koMat = track(
    new THREE.LineBasicMaterial({ color: 0x8e6bff, transparent: true, opacity: 0.11 }),
  );
  const makeCirclePts = (r: number, segs: number, plane: 'xy' | 'xz' | 'yz') => {
    const pts: THREE.Vector3[] = [];
    for (let i = 0; i <= segs; i++) {
      const a = (i / segs) * Math.PI * 2;
      const c = Math.cos(a) * r;
      const s = Math.sin(a) * r;
      if (plane === 'xy') pts.push(new THREE.Vector3(c, s, 0));
      else if (plane === 'xz') pts.push(new THREE.Vector3(c, 0, s));
      else pts.push(new THREE.Vector3(0, c, s));
    }
    return pts;
  };
  for (const plane of ['xy', 'xz', 'yz'] as const) {
    const g = track(new THREE.BufferGeometry().setFromPoints(makeCirclePts(koRadius, 96, plane)));
    keepOutGroup.add(new THREE.Line(g, koMat));
  }
  targetGroup.add(keepOutGroup);

  // ---------- TRANSLUCENT APPROACH CORRIDOR CONE ----------
  const coneLen = brief.geometry.keep_out_sphere_radius_m;
  const rNear = brief.geometry.corridor_terminal_radius_m;
  const rFar = rNear + coneLen * Math.tan(brief.geometry.corridor_half_angle_rad);
  const corridorGeo = track(new THREE.CylinderGeometry(rFar, rNear, coneLen, 36, 1, true));
  corridorGeo.rotateZ(Math.PI / 2);
  // Grazing-edge-only Fresnel corridor sheath: 0.0 alpha looking through the interior so deep space
  // stays 100% pure #000000 pitch-black, while silhouette edges remain legible from side/orbit views.
  const corridorMat = track(
    new THREE.ShaderMaterial({
      transparent: true,
      depthWrite: false,
      side: THREE.DoubleSide,
      blending: THREE.AdditiveBlending,
      uniforms: {
        uColor: { value: new THREE.Color(0x8e6bff) },
        uOpacity: { value: 0.14 },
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
        uniform vec3 uColor;
        uniform float uOpacity;
        varying vec3 vNormalWorld;
        varying vec3 vViewDir;
        void main() {
          float ndotv = abs(dot(normalize(vNormalWorld), normalize(vViewDir)));
          float rim = pow(clamp(1.0 - ndotv, 1e-4, 1.0), 4.2);
          float alpha = rim * uOpacity;
          if (alpha < 0.003) discard;
          gl_FragColor = vec4(uColor * alpha, alpha);
        }
      `,
    }),
  );
  const corridorMesh = new THREE.Mesh(corridorGeo, corridorMat);
  corridorMesh.position.set(ringPos.x - coneLen / 2, ringPos.y, ringPos.z);
  targetGroup.add(corridorMesh);

  // Crisp corridor wire ribs & longitudinal guide lines
  const corridorWirePts: THREE.Vector3[] = [];
  const ribRanges = [0, 10, 30, 60, 100, 150, 200];
  for (const r of ribRanges) {
    const rad = rNear + r * Math.tan(brief.geometry.corridor_half_angle_rad);
    const x = ringPos.x - r;
    const segs = 48;
    for (let i = 0; i < segs; i++) {
      const a0 = (i / segs) * Math.PI * 2;
      const a1 = ((i + 1) / segs) * Math.PI * 2;
      corridorWirePts.push(
        new THREE.Vector3(x, Math.cos(a0) * rad, Math.sin(a0) * rad),
        new THREE.Vector3(x, Math.cos(a1) * rad, Math.sin(a1) * rad),
      );
    }
  }
  for (let k = 0; k < 4; k++) {
    const a = (k * Math.PI) / 2;
    corridorWirePts.push(
      new THREE.Vector3(ringPos.x, Math.cos(a) * rNear, Math.sin(a) * rNear),
      new THREE.Vector3(ringPos.x - coneLen, Math.cos(a) * rFar, Math.sin(a) * rFar),
    );
  }
  const corridorWireGeo = track(new THREE.BufferGeometry().setFromPoints(corridorWirePts));
  const corridorWireMat = track(
    new THREE.LineBasicMaterial({ color: 0x8e6bff, transparent: true, opacity: 0.19 }),
  );
  const corridorWire = new THREE.LineSegments(corridorWireGeo, corridorWireMat);
  targetGroup.add(corridorWire);

  // Approach centerline out to max_range_m (350m)
  const axisGeo = track(
    new THREE.BufferGeometry().setFromPoints([
      new THREE.Vector3(ringPos.x, 0, 0),
      new THREE.Vector3(ringPos.x - brief.geometry.max_range_m, 0, 0),
    ]),
  );
  const axisMat = track(
    new THREE.LineDashedMaterial({
      color: 0xac95ff,
      dashSize: 2.0,
      gapSize: 1.5,
      transparent: true,
      opacity: 0.45,
    }),
  );
  const axisLine = new THREE.Line(axisGeo, axisMat);
  axisLine.computeLineDistances();
  targetGroup.add(axisLine);

  // ---------- 3 HOLD-POINT GATE RINGS (250m, 30m, 10m) ----------
  const holdGates: HoldGateRig[] = brief.holds.map((h) => {
    const gateRadius = Math.max(0.85, h.max_lateral_offset_m);
    const gateGeo = track(new THREE.TorusGeometry(gateRadius, 0.09, 10, 40));
    gateGeo.rotateY(Math.PI / 2);
    const mat = track(
      new THREE.MeshBasicMaterial({ color: 0xac95ff, transparent: true, opacity: 0.72 }),
    );
    const ring = new THREE.Mesh(gateGeo, mat);
    ring.position.set(ringPos.x - h.range_m, 0, 0);
    targetGroup.add(ring);

    const label = makeLabelSprite(`HOLD ${Math.round(h.range_m)}M`, '#AC95FF');
    label.position.set(ringPos.x - h.range_m, gateRadius + 1.5, 0);
    targetGroup.add(label);
    return { ring, mat, label, rangeM: h.range_m, done: false };
  });

  // ---------- CORRIDOR-RELATIVE TRAJECTORY RIBBON (in Target Frame D) ----------
  const numPts = Math.max(2, flight.frames.length);
  const ghostPositions = new Float32Array(numPts * 3);
  const activePositions = new Float32Array(numPts * 3);
  const activeColors = new Float32Array(numPts * 3);

  const cCoast = new THREE.Color(0x8e6bff);
  const cFire = new THREE.Color(0xff7a33);
  const cFail = new THREE.Color(0xff5a45);

  for (let i = 0; i < flight.frames.length; i++) {
    const f = flight.frames[i];
    const px = brief.geometry.target_ring_in_d_m[0] + f.ring.d_ring_d[0];
    const py = brief.geometry.target_ring_in_d_m[1] + f.ring.d_ring_d[1];
    const pz = brief.geometry.target_ring_in_d_m[2] + f.ring.d_ring_d[2];
    const v = physToThree([px, py, pz]);
    ghostPositions[i * 3] = v.x;
    ghostPositions[i * 3 + 1] = v.y;
    ghostPositions[i * 3 + 2] = v.z;
    activePositions[i * 3] = v.x;
    activePositions[i * 3 + 1] = v.y;
    activePositions[i * 3 + 2] = v.z;

    const fired = f.on_ticks.some((t) => t > 0);
    const col =
      f.outcome_code >= 2 && f.outcome_code <= 5 ? cFail : fired ? cFire : cCoast;
    activeColors[i * 3] = col.r;
    activeColors[i * 3 + 1] = col.g;
    activeColors[i * 3 + 2] = col.b;
  }

  const ghostGeo = track(new THREE.BufferGeometry());
  ghostGeo.setAttribute('position', new THREE.BufferAttribute(ghostPositions, 3));
  const ghostMat = track(
    new THREE.LineBasicMaterial({ color: 0x8e6bff, transparent: true, opacity: 0.2 }),
  );
  const trailGhost = new THREE.Line(ghostGeo, ghostMat);
  targetGroup.add(trailGhost);

  const activeGeo = track(new THREE.BufferGeometry());
  activeGeo.setAttribute('position', new THREE.BufferAttribute(activePositions, 3));
  activeGeo.setAttribute('color', new THREE.BufferAttribute(activeColors, 3));
  activeGeo.setDrawRange(0, 1);
  const activeMat = track(
    new THREE.LineBasicMaterial({ vertexColors: true, transparent: true, opacity: 0.95 }),
  );
  const trailActive = new THREE.Line(activeGeo, activeMat);
  targetGroup.add(trailActive);

  // ---------- CHASER SPACECRAFT GROUP ----------
  const chaserGroup = new THREE.Group();
  scene.add(chaserGroup);

  // Lightweight fallback silhouette shown until crew_dragon.glb attaches
  const fallbackChaserGroup = new THREE.Group();
  chaserGroup.add(fallbackChaserGroup);

  const fallbackCapsuleMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xf1f1ee,
      metalness: 0.18,
      roughness: 0.38,
    }),
  );
  const lathePts = [
    new THREE.Vector2(0.0, -1.65),
    new THREE.Vector2(1.86, -1.65),
    new THREE.Vector2(1.92, -1.05),
    new THREE.Vector2(1.84, 0.0),
    new THREE.Vector2(1.62, 1.2),
    new THREE.Vector2(1.24, 2.45),
    new THREE.Vector2(0.86, 3.4),
    new THREE.Vector2(0.72, 3.82),
    new THREE.Vector2(0.58, 3.82),
  ];
  const fallbackCapsuleGeo = track(new THREE.LatheGeometry(lathePts, 24));
  fallbackCapsuleGeo.rotateZ(-Math.PI / 2);
  fallbackChaserGroup.add(new THREE.Mesh(fallbackCapsuleGeo, fallbackCapsuleMat));

  const fallbackTrunkGeo = track(new THREE.CylinderGeometry(1.84, 1.88, 2.05, 24, 1, true));
  fallbackTrunkGeo.rotateZ(Math.PI / 2);
  const fallbackTrunk = new THREE.Mesh(fallbackTrunkGeo, fallbackCapsuleMat);
  fallbackTrunk.position.set(-2.72, 0, 0);
  fallbackChaserGroup.add(fallbackTrunk);

  // ---------- 16 EMPIRICAL VACUUM DRACO RCS THRUSTER PLUMES (iss073e0814070) ----------
  const coreTex = track(makeDracoCoreTexture());
  const haloTex = track(makeDracoHaloTexture());
  const flashTex = track(makeDracoFlashTexture());

  // Open frustum with realistic 8cm nozzle throat expanding to 0.42m incandescent core over 1.35m
  const plumeInnerCone = track(new THREE.CylinderGeometry(0.42, 0.08, 1.35, 18, 1, true));
  plumeInnerCone.translate(0, 0.675, 0);

  // Wide (~26 deg half-angle) translucent vacuum vapor expansion mist (0.14m throat -> 1.35m at 2.6m)
  const plumeOuterCone = track(new THREE.CylinderGeometry(1.35, 0.14, 2.6, 20, 1, true));
  plumeOuterCone.translate(0, 1.3, 0);

  const upAxis = new THREE.Vector3(0, 1, 0);
  const plumes: PlumeRig[] = brief.thrusters.map((th) => {
    const pos = physToThree(th.pos);
    // Exhaust shoots in OPPOSITE direction of push force on hull!
    const exhaustDir = physToThree([-th.dir[0], -th.dir[1], -th.dir[2]]).normalize();

    const group = new THREE.Group();
    group.position.copy(pos);
    group.quaternion.setFromUnitVectors(upAxis, exhaustDir);
    // Keep all 16 plume rigs permanently visible & pre-compiled; modulate only scale/opacity (zero ignition churn)
    group.visible = true;
    group.scale.set(0.0001, 0.0001, 0.0001);

    // HDR warm ivory-white throat core (>1.0 triggers subtle optical bloom right at cavity lip)
    const innerMat = track(
      new THREE.MeshBasicMaterial({
        color: new THREE.Color(2.6, 2.42, 2.18),
        map: coreTex,
        transparent: true,
        opacity: 0,
        blending: THREE.AdditiveBlending,
        side: THREE.DoubleSide,
        depthWrite: false,
        toneMapped: false,
      }),
    );
    // Wispy translucent cool-ivory-to-slate vacuum expansion vapor cone
    const outerMat = track(
      new THREE.MeshBasicMaterial({
        color: new THREE.Color(0.92, 0.96, 1.05),
        map: haloTex,
        transparent: true,
        opacity: 0,
        blending: THREE.AdditiveBlending,
        side: THREE.DoubleSide,
        depthWrite: false,
      }),
    );
    // Incandescent nozzle-lip ignition flash sprite (visible from all angles including axial braking jets)
    const flashMat = track(
      new THREE.SpriteMaterial({
        color: new THREE.Color(3.1, 2.85, 2.5),
        map: flashTex,
        transparent: true,
        opacity: 0,
        blending: THREE.AdditiveBlending,
        depthWrite: false,
        toneMapped: false,
      }),
    );
    const inner = new THREE.Mesh(plumeInnerCone, innerMat);
    const outer = new THREE.Mesh(plumeOuterCone, outerMat);
    const flash = new THREE.Sprite(flashMat);
    flash.position.set(0, 0.08, 0);
    flash.scale.set(0.56, 0.56, 1);
    group.add(outer);
    group.add(inner);
    group.add(flash);
    chaserGroup.add(group);

    return { group, inner, outer, flash, innerMat, outerMat, flashMat };
  });

  // ---------- BODY ORIENTATION AXES & VELOCITY VECTOR ----------
  const axesGroup = new THREE.Group();
  const axLen = 5.4;
  axesGroup.add(new THREE.ArrowHelper(physToThree([1, 0, 0]), new THREE.Vector3(), axLen, 0xac95ff, 0.7, 0.35));
  axesGroup.add(new THREE.ArrowHelper(physToThree([0, 1, 0]), new THREE.Vector3(), 3.6, 0x05da96, 0.55, 0.28));
  axesGroup.add(new THREE.ArrowHelper(physToThree([0, 0, 1]), new THREE.Vector3(), 3.6, 0xff7a33, 0.55, 0.28));
  chaserGroup.add(axesGroup);

  const velArrow = new THREE.ArrowHelper(
    new THREE.Vector3(1, 0, 0),
    new THREE.Vector3(),
    4.0,
    0x05da96,
    0.75,
    0.35,
  );
  scene.add(velArrow);

  // ---------- REAL SPACECRAFT LIGHT SOURCES FOR ORBITAL NIGHT (ZERO FAKE AMBIENT FILL, ZERO GREEN ISS LIGHTS) ----------
  // 1. ISS IDA-2 passive docking ring floodlights illuminating the immediate -X capture zone
  const idaFloodLight = new THREE.SpotLight(0xeaf3ff, 0, 11, Math.PI * 0.24, 0.84, 2.0);
  idaFloodLight.position.set(ringPos.x - 0.12, 0.22, 0);
  const idaFloodTarget = new THREE.Object3D();
  idaFloodTarget.position.set(ringPos.x - 10, 0, 0);
  targetGroup.add(idaFloodLight);
  targetGroup.add(idaFloodTarget);
  idaFloodLight.target = idaFloodTarget;

  // 2. Crew Dragon forward IDSS approach floodlights illuminating +X onto IDA-2 / PMA-2
  const dragonFloodLight = new THREE.SpotLight(0xf2f6ff, 0, 13, Math.PI * 0.21, 0.85, 2.0);
  dragonFloodLight.position.set(4.12, 0.16, 0);
  const dragonFloodTarget = new THREE.Object3D();
  dragonFloodTarget.position.set(15, 0, 0);
  chaserGroup.add(dragonFloodLight);
  chaserGroup.add(dragonFloodTarget);
  dragonFloodLight.target = dragonFloodTarget;

  // 3. Transient Draco RCS ignition flash spill (iss073e0814070 warm-ivory core illuminating Dragon hull in night)
  const dracoPlumeLight = new THREE.PointLight(0xfff1dc, 0, 9, 2.0);
  dracoPlumeLight.position.set(3.2, 0.6, 0.6);
  chaserGroup.add(dracoPlumeLight);

  let currentIblScale = 1.0;
  const applyIblToRoot = (root: THREE.Object3D | null, scale: number) => {
    if (!root) return;
    root.traverse((obj) => {
      if ((obj as THREE.Mesh).isMesh) {
        const mesh = obj as THREE.Mesh;
        const mats = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
        for (const mat of mats) {
          if (mat instanceof THREE.MeshStandardMaterial || mat instanceof THREE.MeshPhysicalMaterial) {
            const base = typeof mat.userData.baseEnvMapIntensity === 'number' ? mat.userData.baseEnvMapIntensity : 0.35;
            mat.envMapIntensity = base * scale;
          }
        }
      }
    });
  };
  const setIblScale = (scale: number) => {
    if (Math.abs(scale - currentIblScale) < 0.005) return;
    currentIblScale = scale;
    applyIblToRoot(attachedIss, scale);
    applyIblToRoot(attachedDragon, scale);
  };

  const attachGlbModels = (clones: ClonedSpacecraftAssets) => {
    if (disposed) return;

    if (attachedIss) {
      targetGroup.remove(attachedIss);
    }
    if (attachedDragon) {
      chaserGroup.remove(attachedDragon);
    }

    // Hide lightweight procedural silhouettes cleanly now that high-res GLBs are ready
    fallbackTargetGroup.visible = false;
    fallbackChaserGroup.visible = false;

    // Zero extra rotation needed: Blender export_yup=True maps (x,y,z) -> (x,z,-y) == physToThree!
    attachedIss = clones.iss;
    attachedDragon = clones.dragon;
    targetGroup.add(attachedIss);
    chaserGroup.add(attachedDragon);
    applyIblToRoot(attachedIss, currentIblScale);
    applyIblToRoot(attachedDragon, currentIblScale);

    // Re-anchor all 16 live plasma RCS plumes directly to THRUSTER_00..THRUSTER_15 niobium nozzle lips
    for (let j = 0; j < plumes.length && j < brief.thrusters.length; j++) {
      const anchor = clones.thrusterAnchors[j];
      if (!anchor) continue;
      const th = brief.thrusters[j];
      const physExhaust = physToThree([-th.dir[0], -th.dir[1], -th.dir[2]]).normalize();
      // Validate anchor +Z aligns with physical exhaust vector (never points inward into hull)
      const finalDir = anchor.exhaustDir.dot(physExhaust) > 0.5 ? anchor.exhaustDir : physExhaust;
      // Nudge +2.5cm outside the niobium nozzle lip so plume core exits cleanly with zero clipping
      plumes[j].group.position.copy(anchor.pos).addScaledVector(finalDir, 0.025);
      plumes[j].group.quaternion.setFromUnitVectors(upAxis, finalDir);
    }
  };

  return {
    targetGroup,
    chaserGroup,
    plumes,
    corridorMesh,
    corridorMat,
    corridorWire,
    corridorWireMat,
    axisLine,
    holdGates,
    axesGroup,
    velArrow,
    trailGhost,
    trailActive,
    trailActivePositions: activePositions,
    trailActiveColors: activeColors,
    keepOutGroup,
    hullSphere,
    idaFloodLight,
    dragonFloodLight,
    dracoPlumeLight,
    setIblScale,
    attachGlbModels,
    dispose: () => {
      disposed = true;
      // Detach shared GLB clones WITHOUT disposing their shared cached geometries/textures
      if (attachedIss) {
        targetGroup.remove(attachedIss);
        attachedIss = null;
      }
      if (attachedDragon) {
        chaserGroup.remove(attachedDragon);
        attachedDragon = null;
      }
      scene.remove(targetGroup);
      scene.remove(chaserGroup);
      scene.remove(velArrow);
      for (const d of disposables) {
        d.dispose();
      }
    },
  };
}
