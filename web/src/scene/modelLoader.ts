import * as THREE from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';

export interface LoadedSpacecraftAssets {
  dragonScene: THREE.Group;
  issScene: THREE.Group;
}

export interface ClonedSpacecraftAssets {
  dragon: THREE.Group;
  iss: THREE.Group;
  thrusterAnchors: Array<{ pos: THREE.Vector3; exhaustDir: THREE.Vector3 } | null>;
}

const DRAGON_URL = './models/crew_dragon.glb';
const ISS_URL = './models/iss_harmony_ida.glb';

let cachedAssetsPromise: Promise<LoadedSpacecraftAssets> | null = null;

function configurePbrHierarchy(root: THREE.Object3D): void {
  root.traverse((obj) => {
    if ((obj as THREE.Mesh).isMesh) {
      const mesh = obj as THREE.Mesh;
      mesh.castShadow = true;
      mesh.receiveShadow = true;
      mesh.frustumCulled = true;

      const mats = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
      for (const mat of mats) {
        if (!mat) continue;
        if (mat instanceof THREE.MeshStandardMaterial || mat instanceof THREE.MeshPhysicalMaterial) {
          // Real LEO high-contrast lighting: keep IBL low (0.35) so shadowed faces drop cleanly
          // while brushed aluminum Whipple plates & copper-bronze SAWs catch crisp grazing highlights.
          mat.envMapIntensity = 0.35;
          mat.userData.baseEnvMapIntensity = 0.35;
          if (mat.aoMap) {
            mat.aoMapIntensity = 0.85;
          }
          // Boost nav LEDs & IDSS ring floodlights slightly above 1.05 so UnrealBloomPass adds authentic halation
          if (mat.emissiveMap) {
            mat.emissiveIntensity = Math.max(mat.emissiveIntensity, 2.1);
          }
          mat.needsUpdate = true;
        }
      }
    }
  });
}

function loadGlb(loader: GLTFLoader, url: string): Promise<THREE.Group> {
  return new Promise((resolve, reject) => {
    loader.load(
      url,
      (gltf) => {
        configurePbrHierarchy(gltf.scene);
        gltf.scene.updateMatrixWorld(true);
        resolve(gltf.scene);
      },
      undefined,
      (err) => {
        reject(err instanceof Error ? err : new Error(`Failed to load ${url}: ${String(err)}`));
      },
    );
  });
}

/**
 * Loads both Blender 5.3.0 1:1 PBR spacecraft GLBs once per browser session and caches the result.
 * Both models are exported with export_yup=True matching SpaceBench's (x, z, -y) Three.js basis.
 */
export function loadSpacecraftAssets(): Promise<LoadedSpacecraftAssets> {
  if (!cachedAssetsPromise) {
    const loader = new GLTFLoader();
    cachedAssetsPromise = Promise.all([
      loadGlb(loader, DRAGON_URL),
      loadGlb(loader, ISS_URL),
    ])
      .then(([dragonScene, issScene]) => ({ dragonScene, issScene }))
      .catch((err) => {
        cachedAssetsPromise = null;
        throw err;
      });
  }
  return cachedAssetsPromise;
}

/**
 * Produces lightweight scene-graph clones sharing underlying GPU geometries & 2K WebP textures,
 * and extracts the 16 named THRUSTER_00..THRUSTER_15 nozzle-lip transforms in Dragon local space.
 */
export function cloneSpacecraftAssets(assets: LoadedSpacecraftAssets): ClonedSpacecraftAssets {
  const dragon = assets.dragonScene.clone(true);
  const iss = assets.issScene.clone(true);

  dragon.updateMatrixWorld(true);
  iss.updateMatrixWorld(true);

  const rootInv = new THREE.Matrix4().copy(dragon.matrixWorld).invert();
  const localMat = new THREE.Matrix4();
  const pos = new THREE.Vector3();
  const quat = new THREE.Quaternion();
  const scale = new THREE.Vector3();
  const localZ = new THREE.Vector3(0, 0, 1);

  const thrusterAnchors: Array<{ pos: THREE.Vector3; exhaustDir: THREE.Vector3 } | null> = [];
  for (let i = 0; i < 16; i++) {
    const name = `THRUSTER_${String(i).padStart(2, '0')}`;
    const anchor = dragon.getObjectByName(name);
    if (!anchor) {
      thrusterAnchors.push(null);
      continue;
    }
    localMat.multiplyMatrices(rootInv, anchor.matrixWorld);
    localMat.decompose(pos, quat, scale);
    const exhaustDir = localZ.clone().applyQuaternion(quat).normalize();
    thrusterAnchors.push({ pos: pos.clone(), exhaustDir });
  }

  return { dragon, iss, thrusterAnchors };
}
