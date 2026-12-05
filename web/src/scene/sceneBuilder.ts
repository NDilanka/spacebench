import * as THREE from 'three';
import type { Quat, SimulatedFlight, Vec3, WasmBrief } from '../types/replay';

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

function makePlumeTexture(): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 64;
  canvas.height = 128;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    // Vertical gradient: y=0 is nozzle throat (bright opaque), y=128 is plume tail (transparent)
    const grad = ctx.createLinearGradient(0, 0, 0, 128);
    grad.addColorStop(0.0, 'rgba(255, 255, 255, 1.0)');
    grad.addColorStop(0.22, 'rgba(255, 232, 185, 0.88)');
    grad.addColorStop(0.55, 'rgba(255, 130, 56, 0.42)');
    grad.addColorStop(0.85, 'rgba(142, 107, 255, 0.14)');
    grad.addColorStop(1.0, 'rgba(142, 107, 255, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 64, 128);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.needsUpdate = true;
  return tex;
}

function makeSolarTexture(): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = 256;
  canvas.height = 256;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    ctx.fillStyle = '#111d36';
    ctx.fillRect(0, 0, 256, 256);
    // Individual photovoltaic cells
    ctx.fillStyle = '#182b52';
    for (let y = 4; y < 256; y += 32) {
      for (let x = 4; x < 256; x += 16) {
        ctx.fillRect(x, y, 13, 28);
      }
    }
    // Silver busbars
    ctx.fillStyle = '#5f749c';
    for (let y = 0; y < 256; y += 32) {
      ctx.fillRect(0, y, 256, 2);
    }
    ctx.fillStyle = '#334873';
    for (let x = 0; x < 256; x += 64) {
      ctx.fillRect(x, 0, 2, 256);
    }
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.repeat.set(3, 1);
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
  sprite.scale.set(4.8, 1.2, 1);
  return sprite;
}

export interface PlumeRig {
  group: THREE.Group;
  inner: THREE.Mesh;
  outer: THREE.Mesh;
  innerMat: THREE.MeshBasicMaterial;
  outerMat: THREE.MeshBasicMaterial;
}

export interface HoldGateRig {
  ring: THREE.Mesh;
  mat: THREE.MeshBasicMaterial;
  label: THREE.Sprite;
  done: boolean;
}

export interface SpaceSceneRig {
  targetGroup: THREE.Group;
  chaserGroup: THREE.Group;
  plumes: PlumeRig[];
  corridorMesh: THREE.Mesh;
  corridorMat: THREE.MeshBasicMaterial;
  corridorWire: THREE.LineSegments;
  corridorWireMat: THREE.LineBasicMaterial;
  holdGates: HoldGateRig[];
  axesGroup: THREE.Group;
  velArrow: THREE.ArrowHelper;
  trailGhost: THREE.Line;
  trailActive: THREE.Line;
  trailActivePositions: Float32Array;
  trailActiveColors: Float32Array;
  keepOutGroup: THREE.Group;
  hullSphere: THREE.Mesh;
  dispose: () => void;
}

export function buildStarfield(): THREE.Points {
  const count = 2400;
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
    const rad = 1100 + rand() * 600;
    const sq = Math.sqrt(1 - u * u);
    positions[i * 3] = rad * sq * Math.cos(phi);
    positions[i * 3 + 1] = rad * u;
    positions[i * 3 + 2] = rad * sq * Math.sin(phi);
    const bright = 0.45 + rand() * 0.55;
    const tint = rand();
    colors[i * 3] = bright * (tint > 0.8 ? 0.85 : 1.0);
    colors[i * 3 + 1] = bright * (tint > 0.8 ? 0.9 : 0.98);
    colors[i * 3 + 2] = bright * (tint < 0.2 ? 0.85 : 1.0);
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(positions, 3));
  geo.setAttribute('color', new THREE.BufferAttribute(colors, 3));
  const mat = new THREE.PointsMaterial({
    size: 1.8,
    vertexColors: true,
    transparent: true,
    opacity: 0.72,
    sizeAttenuation: true,
    depthWrite: false,
  });
  return new THREE.Points(geo, mat);
}

export function buildSpaceScene(scene: THREE.Scene, brief: WasmBrief, flight: SimulatedFlight): SpaceSceneRig {
  const disposables: Array<{ dispose: () => void }> = [];
  const track = <T extends { dispose: () => void }>(item: T): T => {
    disposables.push(item);
    return item;
  };

  const solarTex = track(makeSolarTexture());

  // ---------- TARGET STATION GROUP (anchored at target.pos_i, target.quat_d_to_i) ----------
  const targetGroup = new THREE.Group();
  scene.add(targetGroup);

  const hullMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xd4d6d2,
      metalness: 0.52,
      roughness: 0.42,
    }),
  );
  const darkMetalMat = track(
    new THREE.MeshStandardMaterial({
      color: 0x3b3e42,
      metalness: 0.65,
      roughness: 0.35,
    }),
  );
  const goldFoilMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xb99446,
      metalness: 0.78,
      roughness: 0.32,
    }),
  );
  const solarMat = track(
    new THREE.MeshStandardMaterial({
      map: solarTex,
      metalness: 0.35,
      roughness: 0.25,
      side: THREE.DoubleSide,
    }),
  );

  // Main Harmony-style pressurized station node along +X_D (behind passive ring at -5m)
  const nodeGeo = track(new THREE.CylinderGeometry(2.15, 2.15, 8.8, 28));
  nodeGeo.rotateZ(Math.PI / 2);
  const nodeMesh = new THREE.Mesh(nodeGeo, hullMat);
  nodeMesh.position.set(1.6, 0, 0);
  targetGroup.add(nodeMesh);

  // Aft transverse laboratory module
  const labGeo = track(new THREE.CylinderGeometry(1.75, 1.75, 12.0, 24));
  labGeo.rotateX(Math.PI / 2);
  const labMesh = new THREE.Mesh(labGeo, hullMat);
  labMesh.position.set(3.2, 0, 0);
  targetGroup.add(labMesh);

  // Structural MLI rings on main node
  for (const xPos of [-1.2, 1.2, 4.4]) {
    const bandGeo = track(new THREE.CylinderGeometry(2.22, 2.22, 0.36, 28));
    bandGeo.rotateZ(Math.PI / 2);
    const band = new THREE.Mesh(bandGeo, xPos === -1.2 ? goldFoilMat : darkMetalMat);
    band.position.set(xPos, 0, 0);
    targetGroup.add(band);
  }

  // PMA / IDA docking adapter cone extending from node front (-2.8m) to passive ring (-5.0m)
  const pmaGeo = track(new THREE.CylinderGeometry(0.74, 1.48, 2.2, 24));
  pmaGeo.rotateZ(Math.PI / 2);
  const pmaMesh = new THREE.Mesh(pmaGeo, darkMetalMat);
  pmaMesh.position.set(-3.9, 0, 0);
  targetGroup.add(pmaMesh);

  // Passive IDSS Docking Ring at exact simulator coordinate target_ring_in_d_m = [-5, 0, 0]
  const ringPos = physToThree(brief.geometry.target_ring_in_d_m);
  const ringRadius = brief.geometry.ring_capture_aperture_m;
  const passiveRingGroup = new THREE.Group();
  passiveRingGroup.position.copy(ringPos);
  targetGroup.add(passiveRingGroup);

  const ringTorusGeo = track(new THREE.TorusGeometry(ringRadius, 0.085, 14, 36));
  ringTorusGeo.rotateY(Math.PI / 2);
  const passiveRingMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xe6e7e4,
      metalness: 0.8,
      roughness: 0.22,
      emissive: 0x1b1236,
      emissiveIntensity: 0.35,
    }),
  );
  passiveRingGroup.add(new THREE.Mesh(ringTorusGeo, passiveRingMat));

  // 3 IDSS passive alignment petals
  const petalGeo = track(new THREE.BoxGeometry(0.28, 0.22, 0.06));
  for (let p = 0; p < 3; p++) {
    const ang = (p * 2 * Math.PI) / 3 + Math.PI / 6;
    const petal = new THREE.Mesh(petalGeo, darkMetalMat);
    petal.position.set(-0.08, Math.sin(ang) * (ringRadius + 0.08), Math.cos(ang) * (ringRadius + 0.08));
    petal.rotation.x = -ang;
    passiveRingGroup.add(petal);
  }

  // Optical COAS docking alignment target crosshair on passive port face
  const coasMat = track(new THREE.LineBasicMaterial({ color: 0x05da96, transparent: true, opacity: 0.9 }));
  const coasPts = [
    new THREE.Vector3(-0.05, -0.45, 0),
    new THREE.Vector3(-0.05, 0.45, 0),
    new THREE.Vector3(-0.05, 0, -0.45),
    new THREE.Vector3(-0.05, 0, 0.45),
    // Standoff alignment pin protruding toward chaser (-X)
    new THREE.Vector3(-0.05, 0, 0),
    new THREE.Vector3(-0.42, 0, 0),
  ];
  const coasGeo = track(new THREE.BufferGeometry().setFromPoints(coasPts));
  passiveRingGroup.add(new THREE.LineSegments(coasGeo, coasMat));

  // Integrated Truss + Dual Solar Array Wings (along Z_three = -Y_D)
  const trussGeo = track(new THREE.BoxGeometry(1.1, 1.1, 26.0));
  const trussMesh = new THREE.Mesh(trussGeo, darkMetalMat);
  trussMesh.position.set(2.4, 0, 0);
  targetGroup.add(trussMesh);

  const wingGeo = track(new THREE.BoxGeometry(3.4, 0.08, 10.5));
  for (const side of [-1, 1]) {
    for (const xOff of [1.2, 5.1]) {
      const wing = new THREE.Mesh(wingGeo, solarMat);
      wing.position.set(xOff, 0, side * 12.2);
      wing.rotation.x = 0.25 * side;
      targetGroup.add(wing);
    }
  }

  // Subtle station hull exclusion sphere (4.5 m)
  const hullSphereGeo = track(new THREE.SphereGeometry(brief.geometry.station_hull_radius_m, 24, 16));
  const hullSphereMat = track(
    new THREE.MeshBasicMaterial({
      color: 0xff5a45,
      wireframe: true,
      transparent: true,
      opacity: 0.07,
      depthWrite: false,
    }),
  );
  const hullSphere = new THREE.Mesh(hullSphereGeo, hullSphereMat);
  targetGroup.add(hullSphere);

  // Subtle 200 m Keep-Out Sphere equatorial & meridian reference rings
  const keepOutGroup = new THREE.Group();
  const koRadius = brief.geometry.keep_out_sphere_radius_m;
  const koMat = track(
    new THREE.LineBasicMaterial({ color: 0x8e6bff, transparent: true, opacity: 0.16 }),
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
  // Extends from passive ring (x = ringPos.x = -5) along -X_D to range = 200m (keep-out sphere)
  const coneLen = brief.geometry.keep_out_sphere_radius_m;
  const rNear = brief.geometry.corridor_terminal_radius_m;
  const rFar = rNear + coneLen * Math.tan(brief.geometry.corridor_half_angle_rad);
  // Three.js CylinderGeometry(radiusTop, radiusBottom, height): top is +Y, bottom is -Y
  // Rotate Z by +PI/2 -> +Y maps to -X, -Y maps to +X! So top = far (-X), bottom = near (+X)!
  const corridorGeo = track(new THREE.CylinderGeometry(rFar, rNear, coneLen, 36, 1, true));
  corridorGeo.rotateZ(Math.PI / 2);
  const corridorMat = track(
    new THREE.MeshBasicMaterial({
      color: 0x8e6bff,
      transparent: true,
      opacity: 0.055,
      side: THREE.DoubleSide,
      depthWrite: false,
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
    new THREE.LineBasicMaterial({ color: 0x8e6bff, transparent: true, opacity: 0.28 }),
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
    label.position.set(ringPos.x - h.range_m, gateRadius + 1.8, 0);
    targetGroup.add(label);
    return { ring, mat, label, done: false };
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
    // Position of chaser active ring in Target Frame D: p = target_ring_in_d + d_ring_d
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

  // ---------- CREW DRAGON-INSPIRED CHASER SPACECRAFT ----------
  const chaserGroup = new THREE.Group();
  scene.add(chaserGroup);

  const capsuleWhiteMat = track(
    new THREE.MeshStandardMaterial({
      color: 0xf1f1ee,
      metalness: 0.18,
      roughness: 0.38,
    }),
  );
  const thermalBlackMat = track(
    new THREE.MeshStandardMaterial({
      color: 0x1e1f22,
      metalness: 0.35,
      roughness: 0.65,
    }),
  );
  const accentVioletMat = track(
    new THREE.MeshStandardMaterial({
      color: 0x8e6bff,
      emissive: 0x411bb0,
      emissiveIntensity: 0.45,
      metalness: 0.3,
      roughness: 0.35,
    }),
  );

  // Aerodynamic Crew Dragon gumdrop capsule profile revolved around +X_B
  // LatheGeometry revolves around Y, then we rotateZ(-PI/2) so +Y -> +X_B!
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
  const capsuleGeo = track(new THREE.LatheGeometry(lathePts, 32));
  capsuleGeo.rotateZ(-Math.PI / 2);
  const capsuleMesh = new THREE.Mesh(capsuleGeo, capsuleWhiteMat);
  chaserGroup.add(capsuleMesh);

  // PICA-X Heatshield rim + aft Service Trunk (-3.7m to -1.65m)
  const shieldGeo = track(new THREE.CylinderGeometry(1.9, 1.88, 0.25, 32));
  shieldGeo.rotateZ(Math.PI / 2);
  const shieldMesh = new THREE.Mesh(shieldGeo, thermalBlackMat);
  shieldMesh.position.set(-1.62, 0, 0);
  chaserGroup.add(shieldMesh);

  const trunkGeo = track(new THREE.CylinderGeometry(1.84, 1.88, 2.05, 32, 1, true));
  trunkGeo.rotateZ(Math.PI / 2);
  const trunkMesh = new THREE.Mesh(trunkGeo, capsuleWhiteMat);
  trunkMesh.position.set(-2.72, 0, 0);
  chaserGroup.add(trunkMesh);

  // Recessed hollow aft trunk interior + structural aft rim ring + equipment bulkhead
  const trunkInnerGeo = track(new THREE.CylinderGeometry(1.76, 1.76, 1.98, 28, 1, true));
  trunkInnerGeo.rotateZ(Math.PI / 2);
  const trunkInnerMat = track(
    new THREE.MeshStandardMaterial({
      color: 0x16171a,
      metalness: 0.45,
      roughness: 0.78,
      side: THREE.BackSide,
    }),
  );
  const trunkInner = new THREE.Mesh(trunkInnerGeo, trunkInnerMat);
  trunkInner.position.set(-2.74, 0, 0);
  chaserGroup.add(trunkInner);

  const bulkheadGeo = track(new THREE.CylinderGeometry(1.75, 1.75, 0.12, 28));
  bulkheadGeo.rotateZ(Math.PI / 2);
  const bulkhead = new THREE.Mesh(bulkheadGeo, thermalBlackMat);
  bulkhead.position.set(-1.85, 0, 0);
  chaserGroup.add(bulkhead);

  const aftRimGeo = track(new THREE.TorusGeometry(1.83, 0.065, 10, 32));
  aftRimGeo.rotateY(Math.PI / 2);
  const aftRim = new THREE.Mesh(aftRimGeo, darkMetalMat);
  aftRim.position.set(-3.74, 0, 0);
  chaserGroup.add(aftRim);

  // Subtle vertical stabilizer fins on aft trunk (4x)
  const finGeo = track(new THREE.BoxGeometry(1.5, 0.08, 0.34));
  for (let k = 0; k < 4; k++) {
    const a = (k * Math.PI) / 2 + Math.PI / 4;
    const fin = new THREE.Mesh(finGeo, capsuleWhiteMat);
    fin.position.set(-2.78, Math.sin(a) * 1.98, Math.cos(a) * 1.98);
    fin.rotation.x = -a;
    chaserGroup.add(fin);
  }

  // Solar panel wrap on dorsal trunk half
  const trunkSolarGeo = track(new THREE.CylinderGeometry(1.87, 1.9, 1.7, 24, 1, true, 0, Math.PI));
  trunkSolarGeo.rotateZ(Math.PI / 2);
  const trunkSolar = new THREE.Mesh(trunkSolarGeo, solarMat);
  trunkSolar.position.set(-2.72, 0, 0);
  chaserGroup.add(trunkSolar);

  // Subtle violet mission stripe around capsule waist
  const stripeGeo = track(new THREE.CylinderGeometry(1.66, 1.72, 0.14, 32));
  stripeGeo.rotateZ(Math.PI / 2);
  const stripeMesh = new THREE.Mesh(stripeGeo, accentVioletMat);
  stripeMesh.position.set(1.02, 0, 0);
  chaserGroup.add(stripeMesh);

  // Crew cabin dark windows
  const winGeo = track(new THREE.BoxGeometry(0.45, 0.26, 0.14));
  for (const angle of [0.35, -0.35]) {
    const win = new THREE.Mesh(winGeo, thermalBlackMat);
    win.position.set(1.85, Math.sin(angle) * 1.38, Math.cos(angle) * 1.38);
    win.lookAt(1.85, Math.sin(angle) * 3, Math.cos(angle) * 3);
    chaserGroup.add(win);
  }

  // Active IDSS Docking Ring at exact simulator chaser_ring_body_m = [+4.0, 0, 0]
  const chaserRingPos = physToThree(brief.geometry.chaser_ring_body_m);
  const activeRingGeo = track(new THREE.TorusGeometry(ringRadius, 0.08, 12, 32));
  activeRingGeo.rotateY(Math.PI / 2);
  const activeRingMesh = new THREE.Mesh(activeRingGeo, passiveRingMat);
  activeRingMesh.position.copy(chaserRingPos);
  chaserGroup.add(activeRingMesh);

  // Open nosecone clamshell stowed above nose
  const noseCapGeo = track(new THREE.SphereGeometry(0.72, 20, 12, 0, Math.PI * 2, 0, Math.PI * 0.45));
  const noseCap = new THREE.Mesh(noseCapGeo, capsuleWhiteMat);
  noseCap.position.set(3.45, 1.05, 0);
  noseCap.rotation.z = 0.65;
  chaserGroup.add(noseCap);

  // ---------- 4 RCS PODS + 16 LIVE FIRING THRUSTER PLUMES ----------
  const podGeo = track(new THREE.BoxGeometry(0.95, 0.42, 0.42));
  const nozzleGeo = track(new THREE.ConeGeometry(0.11, 0.26, 10, 1, true));
  const podCoords: Vec3[] = [
    [0, 2, 0],
    [0, -2, 0],
    [0, 0, 2],
    [0, 0, -2],
  ];
  for (const p of podCoords) {
    const pod = new THREE.Mesh(podGeo, thermalBlackMat);
    const pv = physToThree(p);
    pod.position.copy(pv).multiplyScalar(0.92);
    chaserGroup.add(pod);
  }

  const plumeTex = track(makePlumeTexture());

  const plumeInnerCone = track(new THREE.ConeGeometry(0.18, 2.1, 14, 1, true));
  // Flip cone so apex is at origin (nozzle throat) and base fans outward along +Y with alpha fading to 0
  plumeInnerCone.rotateX(Math.PI);
  plumeInnerCone.translate(0, 1.05, 0);

  const plumeOuterCone = track(new THREE.ConeGeometry(0.44, 3.6, 14, 1, true));
  plumeOuterCone.rotateX(Math.PI);
  plumeOuterCone.translate(0, 1.8, 0);

  const upAxis = new THREE.Vector3(0, 1, 0);
  const plumes: PlumeRig[] = brief.thrusters.map((th) => {
    const pos = physToThree(th.pos);
    // Exhaust shoots in OPPOSITE direction of push force on hull!
    const exhaustDir = physToThree([-th.dir[0], -th.dir[1], -th.dir[2]]).normalize();

    const nozzle = new THREE.Mesh(nozzleGeo, darkMetalMat);
    nozzle.position.copy(pos);
    nozzle.quaternion.setFromUnitVectors(upAxis, exhaustDir.clone().negate());
    chaserGroup.add(nozzle);

    const group = new THREE.Group();
    group.position.copy(pos);
    group.quaternion.setFromUnitVectors(upAxis, exhaustDir);
    group.visible = false;

    const innerMat = track(
      new THREE.MeshBasicMaterial({
        color: 0xfff3dc,
        map: plumeTex,
        transparent: true,
        opacity: 0.95,
        blending: THREE.AdditiveBlending,
        side: THREE.DoubleSide,
        depthWrite: false,
      }),
    );
    const outerMat = track(
      new THREE.MeshBasicMaterial({
        color: 0xff7a33,
        map: plumeTex,
        transparent: true,
        opacity: 0.72,
        blending: THREE.AdditiveBlending,
        side: THREE.DoubleSide,
        depthWrite: false,
      }),
    );
    const inner = new THREE.Mesh(plumeInnerCone, innerMat);
    const outer = new THREE.Mesh(plumeOuterCone, outerMat);
    group.add(outer);
    group.add(inner);
    chaserGroup.add(group);

    return { group, inner, outer, innerMat, outerMat };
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

  return {
    targetGroup,
    chaserGroup,
    plumes,
    corridorMesh,
    corridorMat,
    corridorWire,
    corridorWireMat,
    holdGates,
    axesGroup,
    velArrow,
    trailGhost,
    trailActive,
    trailActivePositions: activePositions,
    trailActiveColors: activeColors,
    keepOutGroup,
    hullSphere,
    dispose: () => {
      scene.remove(targetGroup);
      scene.remove(chaserGroup);
      scene.remove(velArrow);
      for (const d of disposables) {
        d.dispose();
      }
    },
  };
}
