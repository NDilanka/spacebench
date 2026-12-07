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

function applyTextureAnisotropy(mat: THREE.MeshStandardMaterial | THREE.MeshPhysicalMaterial, maxAnisotropy: number): void {
  const aniso = Math.max(1, Math.min(16, maxAnisotropy));
  const maps: Array<THREE.Texture | null | undefined> = [
    mat.map,
    mat.normalMap,
    mat.roughnessMap,
    mat.metalnessMap,
    mat.aoMap,
    mat.emissiveMap,
  ];
  for (const tex of maps) {
    if (!tex) continue;
    tex.anisotropy = aniso;
    tex.needsUpdate = true;
  }
}

function configurePbrHierarchy(root: THREE.Object3D, maxAnisotropy: number): void {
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
          // while 3K-4K v3 MLI blankets, Whipple fasteners & copper-bronze SAWs stay razor-sharp at grazing angles.
          mat.envMapIntensity = 0.35;
          mat.userData.baseEnvMapIntensity = 0.35;
          applyTextureAnisotropy(mat, maxAnisotropy);
          if (mat.aoMap) {
            mat.aoMapIntensity = 0.9;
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

function loadGlb(loader: GLTFLoader, url: string, maxAnisotropy: number): Promise<THREE.Group> {
  return new Promise((resolve, reject) => {
    loader.load(
      url,
      (gltf) => {
        configurePbrHierarchy(gltf.scene, maxAnisotropy);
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
 * Loads both Blender 5.3.0 v3 micro-detail 1:1 PBR spacecraft GLBs once per browser session and caches the result.
 * Both models are exported with export_yup=True matching SpaceBench's (x, z, -y) Three.js basis.
 */
export function loadSpacecraftAssets(maxAnisotropy = 8): Promise<LoadedSpacecraftAssets> {
  if (!cachedAssetsPromise) {
    const loader = new GLTFLoader();
    cachedAssetsPromise = Promise.all([
      loadGlb(loader, DRAGON_URL, maxAnisotropy),
      loadGlb(loader, ISS_URL, maxAnisotropy),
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
function cloneForNewContext(root: THREE.Object3D): void {
  const texCache = new Map<THREE.Texture, THREE.Texture>();
  const cloneTex = (t: THREE.Texture | null | undefined): THREE.Texture | null => {
    if (!t) return null;
    let c = texCache.get(t);
    if (!c) {
      c = t.clone();
      c.needsUpdate = true;
      texCache.set(t, c);
    }
    return c;
  };
  const cloneMat = (m: THREE.Material): THREE.Material => {
    const cm = m.clone();
    if (cm instanceof THREE.MeshStandardMaterial || cm instanceof THREE.MeshPhysicalMaterial) {
      cm.map = cloneTex(cm.map);
      cm.normalMap = cloneTex(cm.normalMap);
      cm.roughnessMap = cloneTex(cm.roughnessMap);
      cm.metalnessMap = cloneTex(cm.metalnessMap);
      cm.aoMap = cloneTex(cm.aoMap);
      cm.emissiveMap = cloneTex(cm.emissiveMap);
      cm.needsUpdate = true;
    }
    return cm;
  };
  root.traverse((obj) => {
    if ((obj as THREE.Mesh).isMesh) {
      const mesh = obj as THREE.Mesh;
      mesh.geometry = mesh.geometry.clone();
      mesh.material = Array.isArray(mesh.material) ? mesh.material.map(cloneMat) : cloneMat(mesh.material);
    }
  });
}

export function cloneSpacecraftAssets(assets: LoadedSpacecraftAssets): ClonedSpacecraftAssets {
  const dragon = assets.dragonScene.clone(true);
  const iss = assets.issScene.clone(true);
  cloneForNewContext(dragon);
  cloneForNewContext(iss);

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
