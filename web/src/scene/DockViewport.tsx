import React, { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { EffectComposer } from 'three/examples/jsm/postprocessing/EffectComposer.js';
import { OutputPass } from 'three/examples/jsm/postprocessing/OutputPass.js';
import { RenderPass } from 'three/examples/jsm/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/examples/jsm/postprocessing/UnrealBloomPass.js';
import type { CameraOpticsMode, CameraPreset, InterpolatedSample, SimulatedFlight } from '../types/replay';
import { sampleFlightAtTime } from '../sim/interpolate';
import { cloneSpacecraftAssets, loadSpacecraftAssets } from './modelLoader';
import {
  computeTargetEv100,
  createBroadcastDownlinkPass,
  createOrbitalSensorPass,
  ev100ToSceneExposure,
  NASA_DAY_EV100,
} from './orbitalCameraPass';
import { buildOrbitalEarthHorizon, buildOrbitalEnvironment } from './orbitalEnv';
import { computeOrbitalLighting, type OrbitalLightingState, type OrbitalPhaseMode } from './orbitalLighting';
import { buildSpaceScene, physToThree, quatPhysToThree, type SpaceSceneRig } from './sceneBuilder';

export interface OrbitSyncState {
  offset: [number, number, number];
  sourceId: string;
}

interface DockViewportProps {
  viewportId: string;
  flight: SimulatedFlight | null;
  sample: InterpolatedSample | null;
  cameraPreset: CameraPreset;
  orbitalPhase?: OrbitalPhaseMode;
  cameraOpticsMode?: CameraOpticsMode;
  showBroadcastHud?: boolean;
  betaDeg?: number;
  showVectors: boolean;
  showCorridor: boolean;
  isPlaying: boolean;
  liveTimeRef?: React.MutableRefObject<number>;
  playbackSpeed?: number;
  label?: string;
  compact?: boolean;
  orbitSync?: OrbitSyncState | null;
  onOrbitChange?: (state: OrbitSyncState) => void;
  onCameraPresetChange?: (preset: CameraPreset) => void;
  loading?: boolean;
  progress?: { done: number; total: number };
  error?: string | null;
}

const CAMERA_PRESETS: Array<{ id: CameraPreset; label: string }> = [
  { id: 'chase', label: 'Chase' },
  { id: 'boresight', label: 'Boresight' },
  { id: 'corridor', label: 'Corridor' },
  { id: 'orbit', label: 'Free Orbit' },
];

export const DockViewport: React.FC<DockViewportProps> = ({
  viewportId,
  flight,
  sample,
  cameraPreset,
  orbitalPhase = 'auto',
  cameraOpticsMode = 'clean',
  showBroadcastHud = false,
  betaDeg = 28,
  showVectors,
  showCorridor,
  isPlaying,
  liveTimeRef,
  playbackSpeed = 4,
  label,
  compact = false,
  orbitSync,
  onOrbitChange,
  onCameraPresetChange,
  loading = false,
  progress,
  error,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const rendererRef = useRef<THREE.WebGLRenderer | null>(null);
  const sceneRef = useRef<THREE.Scene | null>(null);
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null);
  const controlsRef = useRef<OrbitControls | null>(null);
  const rigRef = useRef<SpaceSceneRig | null>(null);
  const sampleRef = useRef<InterpolatedSample | null>(sample);
  const presetRef = useRef<CameraPreset>(cameraPreset);
  const orbitalPhaseRef = useRef<OrbitalPhaseMode>(orbitalPhase);
  const opticsModeRef = useRef<CameraOpticsMode>(cameraOpticsMode);
  const betaDegRef = useRef<number>(betaDeg);
  const showVectorsRef = useRef(showVectors);
  const showCorridorRef = useRef(showCorridor);
  const isPlayingRef = useRef(isPlaying);
  const liveTimeRefObj = useRef<React.MutableRefObject<number> | undefined>(liveTimeRef);
  const playbackSpeedRef = useRef<number>(playbackSpeed);
  const flightLiveRef = useRef<SimulatedFlight | null>(flight);
  const orbitOffsetRef = useRef<THREE.Vector3>(new THREE.Vector3(-22, 11, 18));
  const applyingSyncRef = useRef(false);
  const onOrbitChangeRef = useRef(onOrbitChange);
  const [glbLoaded, setGlbLoaded] = useState(false);
  const [earthLoaded, setEarthLoaded] = useState(false);

  sampleRef.current = sample;
  presetRef.current = cameraPreset;
  orbitalPhaseRef.current = orbitalPhase;
  opticsModeRef.current = cameraOpticsMode;
  betaDegRef.current = betaDeg;
  showVectorsRef.current = showVectors;
  showCorridorRef.current = showCorridor;
  isPlayingRef.current = isPlaying;
  liveTimeRefObj.current = liveTimeRef;
  playbackSpeedRef.current = playbackSpeed;
  flightLiveRef.current = flight;
  onOrbitChangeRef.current = onOrbitChange;

  // Apply external orbit camera sync (for Side-by-Side Comparison Mode)
  useEffect(() => {
    if (!orbitSync || orbitSync.sourceId === viewportId) return;
    orbitOffsetRef.current.set(orbitSync.offset[0], orbitSync.offset[1], orbitSync.offset[2]);
    if (presetRef.current === 'orbit' && controlsRef.current && cameraRef.current) {
      applyingSyncRef.current = true;
      cameraRef.current.position.copy(controlsRef.current.target).add(orbitOffsetRef.current);
      controlsRef.current.update();
      applyingSyncRef.current = false;
    }
  }, [orbitSync, viewportId]);

  // Initialize Three.js renderer, AgX optics, UnrealBloomPass, LEO lighting, 4K NASA Earth, and render loop
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const scene = new THREE.Scene();
    // Authentic sunlit LEO photography: pure pitch-black starless space void (#000000)
    scene.background = new THREE.Color(0x000000);
    sceneRef.current = scene;

    const width = Math.max(1, container.clientWidth);
    const height = Math.max(1, container.clientHeight);
    const camera = new THREE.PerspectiveCamera(44, width / height, 0.15, 26000);
    camera.position.set(-280, 14, 24);
    cameraRef.current = camera;

    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      powerPreference: 'high-performance',
      preserveDrawingBuffer: true,
    });
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    renderer.setPixelRatio(dpr);
    renderer.setSize(width, height);
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.toneMapping = THREE.AgXToneMapping ?? THREE.ACESFilmicToneMapping;
    // Physical EV100 exposure gain is applied in linear light inside OrbitalSensorPreTonemapPass before AgX OutputPass
    renderer.toneMappingExposure = 1.0;
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    container.appendChild(renderer.domElement);
    rendererRef.current = renderer;

    // HDR 16-bit EffectComposer: RenderPass -> UnrealBloomPass -> V4 Linear Sensor Pass -> AgX OutputPass -> V5 Broadcast Downlink Pass
    const composer = new EffectComposer(renderer);
    composer.setPixelRatio(dpr);
    composer.setSize(width, height);

    const renderPass = new RenderPass(scene, camera);
    const bloomPass = new UnrealBloomPass(
      new THREE.Vector2(width * dpr, height * dpr),
      0.26, // subtle real NASA lens halation strength
      0.50, // soft photographic bloom radius
      1.08, // high threshold: only >1.0 HDR sun glints, nav LEDs, floodlights, and Draco cores bloom
    );
    // Guard against any non-finite HalfFloat pixel poisoning the 5-level Gaussian bloom pyramid
    bloomPass.materialHighPassFilter.fragmentShader = bloomPass.materialHighPassFilter.fragmentShader.replace(
      'vec4 texel = texture2D( tDiffuse, vUv );',
      `vec4 texel = texture2D( tDiffuse, vUv );
      if (any(isnan(texel.rgb)) || any(isinf(texel.rgb))) { texel = vec4(0.0); }
      texel.rgb = clamp(texel.rgb, 0.0, 24.0);`,
    );
    bloomPass.materialHighPassFilter.needsUpdate = true;

    const sensorPass = createOrbitalSensorPass();
    sensorPass.uniforms.uResolution.value.set(width * dpr, height * dpr);

    const outputPass = new OutputPass();

    const broadcastPass = createBroadcastDownlinkPass();
    broadcastPass.uniforms.uResolution.value.set(width * dpr, height * dpr);

    composer.addPass(renderPass);
    composer.addPass(bloomPass);
    composer.addPass(sensorPass);
    composer.addPass(outputPass);
    composer.addPass(broadcastPass);

    // Real LEO Lighting Rig (blender-assets-report-v2.md Section 4):
    // Unfiltered AM0 Key Sun (5778 K) angled overhead-port-forward to rake IDA-2/Dragon & gleam off bronze SAWs
    const sunDir = new THREE.Vector3(-42, 155, 148).normalize();
    const orbitalEnv = buildOrbitalEnvironment(renderer, sunDir);
    scene.environment = orbitalEnv.texture;

    const sun = new THREE.DirectionalLight(0xfffdf8, 4.45);
    sun.position.copy(sunDir).multiplyScalar(140);
    sun.castShadow = true;
    sun.shadow.mapSize.set(2048, 2048);
    sun.shadow.bias = -0.0004;
    sun.shadow.normalBias = 0.022;
    sun.shadow.camera.near = 20;
    sun.shadow.camera.far = 320;
    sun.shadow.camera.left = -18;
    sun.shadow.camera.right = 18;
    sun.shadow.camera.top = 18;
    sun.shadow.camera.bottom = -18;
    scene.add(sun);
    scene.add(sun.target);

    // Nadir cerulean Earthshine bounce only — pure black sky zenith so orbital shadows stay crisp & deep
    const earthshineHemi = new THREE.HemisphereLight(0x000000, 0x5c8cdb, 0.36);
    scene.add(earthshineHemi);

    // Real 4K NASA Visible Earth curved nadir horizon backdrop
    const earthHorizon = buildOrbitalEarthHorizon(sunDir);
    earthHorizon.group.position.set(0, -6350, 0);
    scene.add(earthHorizon.group);

    let earthCancelled = false;
    earthHorizon.ready.then(() => {
      if (!earthCancelled) setEarthLoaded(true);
    });

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.08;
    controls.minDistance = 4;
    controls.maxDistance = 650;
    controlsRef.current = controls;

    const handleControlChange = () => {
      if (applyingSyncRef.current || presetRef.current !== 'orbit') return;
      const diff = camera.position.clone().sub(controls.target);
      orbitOffsetRef.current.copy(diff);
      onOrbitChangeRef.current?.({
        offset: [diff.x, diff.y, diff.z],
        sourceId: viewportId,
      });
    };
    controls.addEventListener('change', handleControlChange);

    const resizeObs = new ResizeObserver(() => {
      const w = Math.max(1, container.clientWidth);
      const h = Math.max(1, container.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
      composer.setSize(w, h);
      sensorPass.uniforms.uResolution.value.set(w * dpr, h * dpr);
      broadcastPass.uniforms.uResolution.value.set(w * dpr, h * dpr);
    });
    resizeObs.observe(container);

    const tmpChaserPos = new THREE.Vector3();
    const tmpTargetPos = new THREE.Vector3();
    const tmpChaserQuat = new THREE.Quaternion();
    const tmpTargetQuat = new THREE.Quaternion();
    const tmpForward = new THREE.Vector3();
    const tmpUp = new THREE.Vector3();
    const tmpSide = new THREE.Vector3();
    const tmpLook = new THREE.Vector3();
    const tmpVel = new THREE.Vector3();
    const tmpShadowCenter = new THREE.Vector3();
    const tmpSunWorld = new THREE.Vector3();
    const tmpPlumeCentroid = new THREE.Vector3();
    const tmpPassivePos = new THREE.Vector3();
    const tmpRingWorld = new THREE.Vector3();
    const tmpChaserUp = new THREE.Vector3();
    const tmpBoresightLook = new THREE.Vector3();
    const smoothedPlumes = new Float32Array(16);
    let smoothedPlumeLightIntensity = 0;
    const orbitalState: OrbitalLightingState = computeOrbitalLighting(0, orbitalPhaseRef.current, betaDegRef.current);
    let currentEv100 = NASA_DAY_EV100;
    let lastShadowHalfExtent = 18;

    let animId = 0;
    const renderFrame = (nowMs: number) => {
      animId = requestAnimationFrame(renderFrame);
      const rig = rigRef.current;
      // Sample atomically inside rAF from continuous liveTimeRef when available (zero React frame skew)
      const activeFlight = flightLiveRef.current;
      const timeRef = liveTimeRefObj.current;
      const cur =
        activeFlight && timeRef
          ? sampleFlightAtTime(activeFlight, timeRef.current, isPlayingRef.current, playbackSpeedRef.current)
          : sampleRef.current;

      if (rig && cur) {
        physToThree(cur.targetPosI, tmpTargetPos);
        quatPhysToThree(cur.targetQuatDToI, tmpTargetQuat);
        rig.targetGroup.position.copy(tmpTargetPos);
        rig.targetGroup.quaternion.copy(tmpTargetQuat);

        physToThree(cur.chaserPosI, tmpChaserPos);
        quatPhysToThree(cur.chaserQuatI, tmpChaserQuat);
        rig.chaserGroup.position.copy(tmpChaserPos);
        rig.chaserGroup.quaternion.copy(tmpChaserQuat);

        // V3: Simulation-time-driven LVLH orbital lighting cycle (n = 0.0646 deg/s, exact eclipse + terminator + night)
        const phaseMode = orbitalPhaseRef.current;
        computeOrbitalLighting(cur.simTimeS, phaseMode, betaDegRef.current, orbitalState);
        // Transform LVLH sun direction into world frame aligned with station docking frame
        tmpSunWorld.copy(orbitalState.sunDir).applyQuaternion(tmpTargetQuat).normalize();

        // Direct AM0 sun calibrated for physical EV100=14.34 highlight clipping (~0.5% clipped white faces)
        const sunBaseIntensity = 6.65;
        sun.intensity = sunBaseIntensity * orbitalState.sunTransmittance;
        sun.color.copy(orbitalState.sunColor);
        sun.castShadow = orbitalState.sunTransmittance > 0.02;

        // Nadir cerulean Earthshine scales with sub-satellite solar elevation (0.0 in deep eclipse night!)
        earthshineHemi.intensity = 0.34 * orbitalState.earthshineFactor;
        earthshineHemi.groundColor.copy(orbitalState.earthshineColor);
        // Zero out PMREM IBL completely in deep eclipse night (ZERO fake ambient fill!)
        scene.environment = orbitalState.iblScale > 0.01 ? orbitalEnv.texture : null;
        scene.environmentIntensity = orbitalState.iblScale;
        rig.setIblScale(orbitalState.iblScale);

        // Keep curved 4K NASA Earth nadir below approach plane (R=6000m, offset 6350m -> 350m corridor clearance)
        // and rotate Earth at exact LVLH mean motion n = 0.0646 deg/s
        tmpUp.set(0, 1, 0).applyQuaternion(tmpTargetQuat);
        earthHorizon.group.position.copy(tmpTargetPos).addScaledVector(tmpUp, -6350);
        const phaseOffsetRad = THREE.MathUtils.degToRad(orbitalState.orbitalAnomalyDeg);
        earthHorizon.updateSun(tmpSunWorld, orbitalState.earthTrackRad, phaseOffsetRad);

        // Continuous interpolated range (ZERO discrete turn-boundary jumps for camera, shadows & lights!)
        const range = Math.max(0.5, cur.interpRangeM);
        if (range < 45) {
          tmpShadowCenter.lerpVectors(tmpChaserPos, tmpTargetPos, 0.5);
          const half = Math.min(28, Math.max(14, range * 0.52 + 12));
          if (Math.abs(half - lastShadowHalfExtent) > 1.0) {
            sun.shadow.camera.left = -half;
            sun.shadow.camera.right = half;
            sun.shadow.camera.top = half;
            sun.shadow.camera.bottom = -half;
            sun.shadow.camera.updateProjectionMatrix();
            lastShadowHalfExtent = half;
          }
        } else {
          tmpShadowCenter.copy(tmpChaserPos);
          if (Math.abs(10 - lastShadowHalfExtent) > 1.0) {
            sun.shadow.camera.left = -10;
            sun.shadow.camera.right = 10;
            sun.shadow.camera.top = 10;
            sun.shadow.camera.bottom = -10;
            sun.shadow.camera.updateProjectionMatrix();
            lastShadowHalfExtent = 10;
          }
        }
        sun.target.position.copy(tmpShadowCenter);
        sun.position.copy(tmpShadowCenter).addScaledVector(tmpSunWorld, 140);
        sun.target.updateMatrixWorld();

        // Real spacecraft docking floodlights (tight inverse-square LEDs: crisp local illumination in Orbital Night, zero bloom washout)
        const nightBoost = 1.0 - orbitalState.sunTransmittance;
        const closeDim = 0.35 + 0.65 * Math.min(1, range / 10);
        rig.idaFloodLight.intensity = 0.16 + 0.58 * nightBoost * closeDim;
        rig.dragonFloodLight.intensity = 0.20 + 0.72 * nightBoost * closeDim;
        // Scale bloom strength gently in night so post-bloom EV gain never creates milky fog around floodlights
        bloomPass.strength = 0.25 * (0.28 + 0.72 * orbitalState.sunTransmittance);

        // V4: Physically based EV100 damped auto-exposure + Brooks et al. (2019) linear heteroscedastic CMOS noise + Optical Lens MTF
        const optMode = opticsModeRef.current;
        const targetEv = computeTargetEv100(orbitalState.sunTransmittance, orbitalState.earthshineFactor, optMode, range);
        // Damped auto-exposure when playing; snaps immediately when scrubbed/paused for deterministic capture
        if (isPlayingRef.current) {
          currentEv100 += (targetEv - currentEv100) * 0.08;
        } else {
          currentEv100 = targetEv;
        }
        const isoGainFactor = Math.pow(2, Math.max(0, NASA_DAY_EV100 - currentEv100));
        sensorPass.uniforms.uExposureGain.value = ev100ToSceneExposure(currentEv100);
        // Deterministic frame-index seed from replay tick (zero wall-clock nondeterminism when paused!)
        sensorPass.uniforms.uFrameSeed.value = (cur.tickApprox % 997) + 1.0;

        if (optMode === 'broadcast') {
          sensorPass.uniforms.uMtfBlurPx.value = 1.42;
          sensorPass.uniforms.uShotNoiseA.value = 6.8e-5 * Math.min(4.0, isoGainFactor);
          sensorPass.uniforms.uReadNoiseB.value = 1.6e-6 * Math.min(5.0, isoGainFactor);
          sensorPass.uniforms.uVignetteStrength.value = 0.14;
          sensorPass.uniforms.uCaStrength.value = 0.0007;
          broadcastPass.uniforms.uEnabled.value = 1.0;
        } else if (optMode === 'optical_boresight') {
          sensorPass.uniforms.uMtfBlurPx.value = 1.28;
          sensorPass.uniforms.uShotNoiseA.value = 5.8e-5 * Math.min(4.0, isoGainFactor);
          sensorPass.uniforms.uReadNoiseB.value = 1.5e-6 * Math.min(5.0, isoGainFactor);
          sensorPass.uniforms.uVignetteStrength.value = 0.20;
          sensorPass.uniforms.uCaStrength.value = 0.0008;
          broadcastPass.uniforms.uEnabled.value = 0.0;
        } else {
          // 'clean': calibrated Nikon/ISS still camera optics (2-px OLPF/lens MTF + Brooks et al. linear CMOS noise)
          sensorPass.uniforms.uMtfBlurPx.value = 1.24;
          sensorPass.uniforms.uShotNoiseA.value = 5.6e-5 * Math.min(4.0, isoGainFactor);
          sensorPass.uniforms.uReadNoiseB.value = 1.35e-6 * Math.min(5.0, isoGainFactor);
          sensorPass.uniforms.uVignetteStrength.value = 0.07;
          sensorPass.uniforms.uCaStrength.value = 0.0003;
          broadcastPass.uniforms.uEnabled.value = 0.0;
        }

        // Update corridor, guide axis, trajectory trails & keep-out visibility cleanly
        const preset = presetRef.current;
        const isBoresight = preset === 'boresight';
        rig.corridorMesh.visible = showCorridorRef.current;
        rig.corridorWire.visible = showCorridorRef.current;
        rig.axisLine.visible = showCorridorRef.current && !isBoresight;
        rig.trailGhost.visible = showCorridorRef.current && !isBoresight;
        rig.trailActive.visible = showCorridorRef.current && !isBoresight;
        rig.keepOutGroup.visible = showCorridorRef.current;

        const margin = cur.frame.display.corridor_margin_m;
        const breached = cur.frame.outcome === 'corridor_breach' || cur.frame.outcome === 'hull_collision';
        const colHex = breached ? 0xff5a45 : margin < 2.0 ? 0xff7a33 : 0x8e6bff;
        rig.corridorMat.uniforms.uColor.value.setHex(colHex);
        rig.corridorMat.uniforms.uOpacity.value = breached ? 0.34 : 0.14;
        rig.corridorWireMat.color.setHex(colHex);
        rig.hullSphere.visible = showCorridorRef.current && (breached || range > 18);

        // Update hold-point gate colors & hide passed gates in close-up/boresight for unobstructed view
        for (let i = 0; i < rig.holdGates.length; i++) {
          const gate = rig.holdGates[i];
          const done = Boolean(cur.frame.holds_completed[i]);
          if (done !== gate.done) {
            gate.done = done;
            gate.mat.color.setHex(done ? 0x05da96 : 0xac95ff);
          }
          const passedBehind = range < gate.rangeM - 1.5;
          gate.label.visible = showCorridorRef.current && !isBoresight && !passedBehind;
          gate.ring.visible = showCorridorRef.current && (!passedBehind || preset === 'corridor' || preset === 'orbit');
        }

        // Update trajectory draw range up to active turn
        const drawCount = Math.max(1, cur.turnIndex + 1);
        rig.trailActive.geometry.setDrawRange(0, drawCount);

        // Update empirical vacuum Draco RCS plumes without toggling visibility or recompiling shaders:
        // keep all 16 plume rigs permanently mounted/visible and modulate only scale & opacity smoothly.
        const flicker = isPlayingRef.current ? 0.94 + 0.08 * Math.sin(nowMs * 0.04) : 1.0;
        let activePlumeWeight = 0;
        tmpPlumeCentroid.set(0, 0, 0);
        const nightPlumeBoost = 1.0 + 0.45 * nightBoost;
        const plumeAlphaBlend = isPlayingRef.current ? 0.42 : 1.0;
        for (let j = 0; j < rig.plumes.length; j++) {
          const targetInt = cur.thrusterActive[j] ?? 0;
          const intensity =
            smoothedPlumes[j] + (targetInt - smoothedPlumes[j]) * plumeAlphaBlend;
          smoothedPlumes[j] = intensity < 0.002 ? 0 : intensity;
          const p = rig.plumes[j];
          if (smoothedPlumes[j] > 0.002) {
            const k = smoothedPlumes[j];
            const lenScale = (0.72 + 0.68 * k) * flicker * nightPlumeBoost;
            const radScale = (0.82 + 0.28 * k) * (1.0 + 0.15 * nightBoost);
            p.group.scale.set(radScale, lenScale, radScale);
            p.innerMat.opacity = Math.min(1.0, (0.55 + 0.40 * k) * k * nightPlumeBoost);
            p.outerMat.opacity = Math.min(0.58, (0.22 + 0.26 * k) * k * nightPlumeBoost);
            p.flashMat.opacity = Math.min(1.0, (0.65 + 0.35 * k) * k * nightPlumeBoost);
            tmpPlumeCentroid.addScaledVector(p.group.position, k);
            activePlumeWeight += k;
          } else {
            p.group.scale.set(0.0001, 0.0001, 0.0001);
            p.innerMat.opacity = 0;
            p.outerMat.opacity = 0;
            p.flashMat.opacity = 0;
          }
        }
        const targetLightInt =
          activePlumeWeight > 0.01
            ? (0.8 + 11.5 * nightBoost) * Math.min(1.6, activePlumeWeight) * flicker
            : 0;
        if (activePlumeWeight > 0.01) {
          tmpPlumeCentroid.divideScalar(activePlumeWeight);
          rig.dracoPlumeLight.position.copy(tmpPlumeCentroid);
        }
        smoothedPlumeLightIntensity +=
          (targetLightInt - smoothedPlumeLightIntensity) * plumeAlphaBlend;
        rig.dracoPlumeLight.intensity =
          smoothedPlumeLightIntensity < 0.005 ? 0 : smoothedPlumeLightIntensity;

        // Update orientation axes and relative velocity vector (hidden in Boresight for clear COAS view)
        rig.axesGroup.visible = showVectorsRef.current && !isBoresight;
        physToThree(cur.frame.ring.u_ring_d, tmpVel);
        tmpVel.applyQuaternion(tmpTargetQuat);
        const speed = tmpVel.length();
        if (showVectorsRef.current && !isBoresight && speed > 0.005) {
          rig.velArrow.visible = true;
          rig.velArrow.position.copy(tmpChaserPos);
          rig.velArrow.setDirection(tmpVel.normalize());
          rig.velArrow.setLength(Math.min(14, Math.max(2.2, speed * 9.0)), 0.75, 0.36);
        } else {
          rig.velArrow.visible = false;
        }

        // Camera positioning by preset (atomic with pose update, continuous range, zero per-frame allocs)
        if (preset === 'orbit') {
          controls.enabled = true;
          controls.target.copy(tmpChaserPos);
          applyingSyncRef.current = true;
          camera.position.copy(tmpChaserPos).add(orbitOffsetRef.current);
          camera.up.set(0, 1, 0);
          controls.update();
          applyingSyncRef.current = false;
        } else {
          controls.enabled = false;
          if (preset === 'chase') {
            tmpForward.set(1, 0, 0).applyQuaternion(tmpTargetQuat);
            tmpSide.set(0, 0, 1).applyQuaternion(tmpTargetQuat);
            const dist = Math.min(34, Math.max(12, 10 + range * 0.14));
            const heightOff = Math.min(11, Math.max(3.6, 3.0 + range * 0.04));
            const sideOff = Math.min(12, Math.max(3.8, 3.2 + range * 0.04));
            camera.position
              .copy(tmpChaserPos)
              .addScaledVector(tmpForward, -dist)
              .addScaledVector(tmpUp, heightOff)
              .addScaledVector(tmpSide, sideOff);
            tmpPassivePos.set(-5, 0, 0).applyQuaternion(tmpTargetQuat).add(tmpTargetPos);
            // C1 smoothstep blend across 55m..25m (eliminates discontinuous 40m camera snap!)
            const uClose = Math.min(1, Math.max(0, (55 - range) / 30));
            const lookBlend = 0.22 + 0.26 * (uClose * uClose * (3 - 2 * uClose));
            tmpLook.lerpVectors(tmpChaserPos, tmpPassivePos, lookBlend);
            camera.up.copy(tmpUp);
            camera.lookAt(tmpLook);
          } else if (preset === 'boresight') {
            // Chaser active docking port camera at +4.26m (just clear of +4.20m active petals) along +X_B
            tmpRingWorld.set(4.26, 0, 0).applyQuaternion(tmpChaserQuat).add(tmpChaserPos);
            tmpForward.set(1, 0, 0).applyQuaternion(tmpChaserQuat);
            tmpChaserUp.set(0, 1, 0).applyQuaternion(tmpChaserQuat);
            camera.position.copy(tmpRingWorld);
            camera.up.copy(tmpChaserUp);
            tmpBoresightLook.copy(tmpRingWorld).addScaledVector(tmpForward, 50);
            camera.lookAt(tmpBoresightLook);
          } else if (preset === 'corridor') {
            tmpForward.set(1, 0, 0).applyQuaternion(tmpTargetQuat);
            tmpSide.set(0, 0, 1).applyQuaternion(tmpTargetQuat);
            const midRange = Math.max(20, Math.min(155, range * 0.55));
            const span = Math.max(46, Math.min(285, range * 1.15 + 36));
            tmpLook
              .copy(tmpTargetPos)
              .addScaledVector(tmpForward, -(5 + midRange));
            camera.position
              .copy(tmpLook)
              .addScaledVector(tmpSide, span * 1.12)
              .addScaledVector(tmpUp, span * 0.16);
            camera.up.copy(tmpUp);
            camera.lookAt(tmpLook);
          }
        }
      }

      composer.render();
    };

    animId = requestAnimationFrame(renderFrame);

    return () => {
      earthCancelled = true;
      cancelAnimationFrame(animId);
      resizeObs.disconnect();
      controls.removeEventListener('change', handleControlChange);
      controls.dispose();
      earthHorizon.dispose();
      scene.environment = null;
      orbitalEnv.dispose();
      rigRef.current?.dispose();
      rigRef.current = null;
      bloomPass.dispose();
      sensorPass.dispose();
      broadcastPass.dispose();
      composer.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
      if (renderer.domElement.parentNode === container) {
        container.removeChild(renderer.domElement);
      }
    };
  }, [viewportId]);

  const flightReplayKey = flight ? `${flight.replay.id}:${flight.brief.tier}:${flight.replay.seed}` : null;
  const flightRef = useRef<SimulatedFlight | null>(flight);
  flightRef.current = flight;

  // Rebuild spacecraft/station/corridor/trail meshes ONLY when switching to a different flight/scenario,
  // so interactive turn-by-turn stepping in Tab 3 never tears down or reloads the 3D scene/GLB!
  useEffect(() => {
    const scene = sceneRef.current;
    const curFlight = flightRef.current;
    if (!scene) return;
    rigRef.current?.dispose();
    rigRef.current = null;
    setGlbLoaded(false);
    if (!curFlight) return;

    const rig = buildSpaceScene(scene, curFlight.brief, curFlight);
    rigRef.current = rig;
    // Pre-compile all plume, corridor, and light shader pipelines upfront (zero hitch on first ignition)
    if (rendererRef.current && cameraRef.current) {
      rendererRef.current.compile(scene, cameraRef.current);
    }

    let cancelled = false;
    const maxAniso = rendererRef.current?.capabilities.getMaxAnisotropy() ?? 8;
    loadSpacecraftAssets(maxAniso)
      .then((assets) => {
        if (cancelled) return;
        const clones = cloneSpacecraftAssets(assets);
        rig.attachGlbModels(clones);
        if (rendererRef.current && cameraRef.current) {
          rendererRef.current.compile(scene, cameraRef.current);
        }
        setGlbLoaded(true);
      })
      .catch((err) => {
        console.warn('SpaceBench GLB load fallback:', err);
      });

    return () => {
      cancelled = true;
    };
  }, [flightReplayKey]);

  const activeFrame = sample?.frame;
  const firingCount = sample ? sample.thrusterActive.filter((v) => v > 0.01).length : 0;
  const hudOrbital = computeOrbitalLighting(sample?.simTimeS ?? 0, orbitalPhase, betaDeg);
  const hudEv100 = computeTargetEv100(hudOrbital.sunTransmittance, hudOrbital.earthshineFactor, cameraOpticsMode, activeFrame?.ring.range_m ?? 50);

  return (
    <div
      className="viewport-wrap sb-frame"
      data-viewport={viewportId}
      data-glb-loaded={glbLoaded ? 'true' : 'false'}
      data-earth-loaded={earthLoaded ? 'true' : 'false'}
    >
      <div ref={containerRef} style={{ width: '100%', height: '100%' }} />

      {/* Top-Left Flight Badge */}
      <div className="viewport-overlay-tl">
        {label && (
          <div className="viewport-badge">
            <span className="sb-label" style={{ color: 'var(--sb-fg)' }}>
              {label}
            </span>
            {flight && (
              <span
                className={`sb-chip ${
                  flight.frames[flight.frames.length - 1]?.strict_success
                    ? 'sb-chip--mint'
                    : 'sb-chip--alert'
                }`}
              >
                {flight.frames[flight.frames.length - 1]?.strict_success
                  ? 'STRICT DOCK'
                  : (flight.frames[flight.frames.length - 1]?.outcome ?? 'IN FLIGHT').replace(/_/g, ' ')}
              </span>
            )}
          </div>
        )}
        {activeFrame && sample && (
          <div className="viewport-badge" style={{ gap: 10 }}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              RNG{' '}
              <strong style={{ color: 'var(--sb-fg)' }}>
                {sample.interpRangeM.toFixed(2)}m
              </strong>
            </span>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              RATE{' '}
              <strong style={{ color: 'var(--sb-fg)' }}>
                {sample.interpClosingMS >= 0 ? '+' : ''}
                {sample.interpClosingMS.toFixed(3)}m/s
              </strong>
            </span>
            <span
              className="sb-chip sb-chip--orange"
              style={{
                height: 18,
                minWidth: 74,
                justifyContent: 'center',
                fontSize: 9,
                opacity: firingCount > 0 ? 1 : 0,
                transition: 'opacity 90ms linear',
              }}
              aria-hidden={firingCount === 0}
            >
              RCS FIRE ×{Math.max(1, firingCount)}
            </span>
          </div>
        )}
      </div>

      {/* Top-Right Camera Presets */}
      {onCameraPresetChange && (
        <div className="viewport-overlay-tr">
          <div className="sb-tabs" role="group" aria-label="Camera Presets">
            {CAMERA_PRESETS.map((p) => (
              <button
                key={p.id}
                type="button"
                aria-pressed={cameraPreset === p.id}
                onClick={() => onCameraPresetChange(p.id)}
              >
                {compact ? p.label.split(' ')[0] : p.label}
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Boresight COAS Docking Reticle Overlay */}
      {cameraPreset === 'boresight' && activeFrame && (
        <svg
          viewBox="0 0 400 400"
          style={{
            position: 'absolute',
            inset: 0,
            width: '100%',
            height: '100%',
            pointerEvents: 'none',
            zIndex: 6,
          }}
        >
          <circle cx="200" cy="200" r="88" fill="none" stroke="rgba(172,149,255,0.4)" strokeWidth="1" strokeDasharray="4 4" />
          <circle cx="200" cy="200" r="24" fill="none" stroke="rgba(5,218,150,0.65)" strokeWidth="1.2" />
          <line x1="80" y1="200" x2="176" y2="200" stroke="rgba(172,149,255,0.55)" strokeWidth="1" />
          <line x1="224" y1="200" x2="320" y2="200" stroke="rgba(172,149,255,0.55)" strokeWidth="1" />
          <line x1="200" y1="80" x2="200" y2="176" stroke="rgba(172,149,255,0.55)" strokeWidth="1" />
          <line x1="200" y1="224" x2="200" y2="320" stroke="rgba(172,149,255,0.55)" strokeWidth="1" />
          <text x="200" y="68" textAnchor="middle" fill="#AC95FF" fontSize="9" fontFamily="monospace">
            BORESIGHT COAS · ROLL {activeFrame.ring.roll_deg >= 0 ? '+' : ''}
            {activeFrame.ring.roll_deg.toFixed(2)}°
          </text>
          <text x="200" y="344" textAnchor="middle" fill="#05DA96" fontSize="9" fontFamily="monospace">
            P {activeFrame.ring.pitch_deg.toFixed(2)}° · Y {activeFrame.ring.yaw_deg.toFixed(2)}° · LAT{' '}
            {Math.hypot(activeFrame.ring.lateral_m[0], activeFrame.ring.lateral_m[1]).toFixed(3)}M
          </text>
        </svg>
      )}

      {/* Mandatory Persistent SIMULATION Watermark (Bottom-Right, Zero NASA/SpaceX Logos) */}
      <div
        data-simulation-watermark="true"
        style={{
          position: 'absolute',
          right: 10,
          bottom: showBroadcastHud ? 76 : 10,
          zIndex: 8,
          pointerEvents: 'none',
          display: 'flex',
          alignItems: 'center',
          gap: 7,
          padding: '3px 9px',
          background: 'rgba(5, 6, 8, 0.78)',
          border: '1px solid rgba(255, 255, 255, 0.22)',
          borderRadius: 2,
        }}
      >
        <span className="sb-micro" style={{ color: '#F4F6F9', letterSpacing: '0.14em', fontWeight: 700 }}>
          SIMULATION
        </span>
        <span className="sb-micro" style={{ color: 'rgba(255, 255, 255, 0.52)' }}>
          SPACEBENCH 6-DOF WASM · {hudOrbital.regime}
        </span>
      </div>

      {/* V6 Toggleable SpaceBench Broadcast Telemetry HUD (Zero NASA/SpaceX Logos) */}
      {showBroadcastHud && activeFrame && (
        <div
          data-broadcast-hud="true"
          style={{
            position: 'absolute',
            left: 10,
            right: 10,
            bottom: 10,
            zIndex: 9,
            pointerEvents: 'none',
            display: 'grid',
            gridTemplateColumns: '1.25fr 1fr 1.15fr 1.15fr 1fr',
            gap: 8,
            padding: '7px 12px',
            background: 'rgba(6, 7, 10, 0.84)',
            border: '1px solid rgba(172, 149, 255, 0.42)',
            borderTop: '2px solid var(--sb-accent)',
            borderRadius: 4,
            backdropFilter: 'blur(4px)',
          }}
        >
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <span className="sb-micro" style={{ color: 'var(--sb-accent-text)', letterSpacing: '0.09em' }}>
              SPACEBENCH · SIMULATION
            </span>
            <span className="sb-mono" style={{ fontSize: 11, color: 'var(--sb-fg)' }}>
              {cameraOpticsMode.toUpperCase()} · {hudOrbital.regime}
            </span>
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>RANGE / CLOSURE</span>
            <span className="sb-mono" style={{ fontSize: 11.5, color: 'var(--sb-fg)' }}>
              {activeFrame.ring.range_m.toFixed(2)}m · {activeFrame.ring.closing_m_s >= 0 ? '+' : ''}{activeFrame.ring.closing_m_s.toFixed(3)} m/s
            </span>
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>ATT R/P/Y · RATES</span>
            <span className="sb-mono" style={{ fontSize: 11, color: 'var(--sb-fg)' }}>
              {activeFrame.ring.roll_deg.toFixed(1)}°/{activeFrame.ring.pitch_deg.toFixed(1)}°/{activeFrame.ring.yaw_deg.toFixed(1)}° · {Math.hypot(...activeFrame.ring.rel_rate_deg_s).toFixed(2)}°/s
            </span>
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>ORBIT ν / SUN EL / EV100</span>
            <span className="sb-mono" style={{ fontSize: 11, color: 'var(--sb-fg)' }}>
              {hudOrbital.orbitalAnomalyDeg.toFixed(1)}° · {hudOrbital.sunElevationDeg >= 0 ? '+' : ''}{hudOrbital.sunElevationDeg.toFixed(1)}° · EV {hudEv100.toFixed(1)}
            </span>
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 2, textAlign: 'right' }}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>IMPULSE / WASM</span>
            <span className="sb-mono" style={{ fontSize: 11, color: flight?.hashVerified ? 'var(--sb-mint)' : 'var(--sb-fg)' }}>
              {Math.round(activeFrame.fuel.total_n_s).toLocaleString()} N·s · {flight?.hashVerified ? '5/5 VERIFIED' : 'SIM'}
            </span>
          </div>
        </div>
      )}

      {/* Bottom-Left Wasm Re-Sim Indicator */}
      {flight && !showBroadcastHud && (
        <div className="viewport-overlay-bl">
          <div className="viewport-badge" style={{ padding: '3px 8px' }}>
            <span
              className="sb-dot sb-dot--filled"
              style={{
                color:
                  flight.hashVerified === true
                    ? 'var(--sb-mint)'
                    : flight.hashVerified === false
                      ? 'var(--sb-alert)'
                      : 'var(--sb-accent)',
              }}
            />
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              WASM {flight.hashVerified === true ? '5-HASH VERIFIED' : 'SIMULATED'} ·{' '}
              {flight.frames[flight.frames.length - 1]?.hashes.truth.slice(0, 8)}
            </span>
          </div>
        </div>
      )}

      {/* Loading / Error State */}
      {loading && (
        <div className="sim-loading-banner">
          <span className="sb-label" style={{ color: 'var(--sb-accent-text)' }}>
            RE-SIMULATING 6-DOF PHYSICS IN WASM
          </span>
          <div className="progress-bar-outer">
            <div
              className="progress-bar-inner"
              style={{
                width: `${progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 15}%`,
              }}
            />
          </div>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
            TURN {progress?.done ?? 0} / {progress?.total ?? '?'}
          </span>
        </div>
      )}

      {error && !loading && (
        <div className="sim-loading-banner">
          <span className="sb-label" style={{ color: 'var(--sb-alert)' }}>
            WASM SIMULATION ERROR
          </span>
          <span className="sb-mono" style={{ color: 'var(--sb-fg-2)', maxWidth: 360, textAlign: 'center' }}>
            {error}
          </span>
        </div>
      )}
    </div>
  );
};
