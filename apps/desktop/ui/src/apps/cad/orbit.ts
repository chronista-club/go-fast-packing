import {
  Box3, BufferGeometry, Color, DoubleSide, EdgesGeometry, Float32BufferAttribute,
  FrontSide, Group, LineBasicMaterial, LineSegments, Material, Mesh, MeshLambertMaterial,
  OrthographicCamera, Raycaster, Sphere, SRGBColorSpace, Vector2, Vector3, type Camera, type Object3D,
} from "three";
import type { Selection } from "./select";

export type OrbitFrom = "se" | "sw" | "ne" | "nw";
type Vertex = [number, number, number];
export interface OrbitMesh { kind: "wall" | "floor"; floor: string; name: string; color: [number, number, number]; vertices: Vertex[] }
export interface OrbitOpening { floor: string; name: string; wall: string; kind: "door" | "window"; vertices: Vertex[] }
export interface OrbitFloor { name: string; level: number; height: number }
export interface OrbitScene {
  version: 1;
  units: "mm";
  building: string;
  top: string;
  from: OrbitFrom;
  floors?: OrbitFloor[];
  meshes: OrbitMesh[];
  openings?: OrbitOpening[];
}

export interface OrbitTarget { floor: string; sel: Selection }

const record = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
const text = (value: unknown): value is string => typeof value === "string" && value.length <= 1024;

const parsed = new WeakMap<object, OrbitScene | null>();
const finite = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value) && Math.abs(value) <= 10_000_000;

export function parseOrbitScene(value: unknown): OrbitScene | null {
  if (!record(value)) return null;
  let result = parsed.get(value);
  if (result === undefined) parsed.set(value, result = checkOrbitScene(value));
  return result;
}

function checkOrbitScene(value: Record<string, unknown>): OrbitScene | null {
  if (value.version !== 1 || value.units !== "mm"
    || !text(value.building) || !text(value.top) || !["se", "sw", "ne", "nw"].includes(String(value.from))
    || !Array.isArray(value.meshes) || !value.meshes.length || value.meshes.length > 20_000) return null;
  let vertexCount = 0;
  const vertices = (list: unknown): boolean => {
    if (!Array.isArray(list) || !list.length || list.length % 3 !== 0) return false;
    vertexCount += list.length;
    return vertexCount <= 300_000 && list.every((v: unknown) => Array.isArray(v) && v.length === 3 && v.every(finite));
  };
  for (const mesh of value.meshes) {
    if (!record(mesh) || (mesh.kind !== "wall" && mesh.kind !== "floor") || !text(mesh.name) || !text(mesh.floor)
      || !Array.isArray(mesh.color) || mesh.color.length !== 3
      || !mesh.color.every((c: unknown) => typeof c === "number" && Number.isInteger(c) && c >= 0 && c <= 255)
      || !vertices(mesh.vertices)) return null;
  }
  if (value.floors !== undefined) {
    if (!Array.isArray(value.floors) || value.floors.length > 1_000) return null;
    for (const floor of value.floors) if (!record(floor) || !text(floor.name) || !finite(floor.level) || !finite(floor.height)) return null;
  }
  if (value.openings !== undefined) {
    if (!Array.isArray(value.openings) || value.openings.length > 20_000) return null;
    for (const opening of value.openings) {
      if (!record(opening) || (opening.kind !== "door" && opening.kind !== "window") || !text(opening.name) || !text(opening.floor)
        || !text(opening.wall) || !vertices(opening.vertices)) return null;
    }
  }
  return value as unknown as OrbitScene;
}

/** SVG に埋まった形状を読む。古い図・未知の版・壊れた形状は null。静止画を表示する。native と同じ 4 MiB 上限。 */
export function readOrbitScene(svg: string): OrbitScene | null {
  if (svg.length > 4 * 1024 * 1024) return null;
  try {
    const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
    if (doc.doctype || doc.querySelector("parsererror") || doc.documentElement.localName !== "svg") return null;
    const nodes = doc.querySelectorAll('metadata[id="gfp-orbit-scene"][data-encoding="base64"]');
    if (nodes.length !== 1) return null;
    const bytes = Uint8Array.from(atob(nodes[0].textContent?.trim() ?? ""), (c) => c.charCodeAt(0));
    return parseOrbitScene(JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes)));
  } catch {
    return null;
  }
}

export function sceneUpTo(scene: OrbitScene, top: string): OrbitScene {
  const index = scene.floors?.findIndex((floor) => floor.name === top) ?? -1;
  if (!scene.floors || index < 0 || index === scene.floors.length - 1) return scene;
  const shown = new Set(scene.floors.slice(0, index + 1).map((floor) => floor.name));
  return { ...scene, top, meshes: scene.meshes.filter((mesh) => shown.has(mesh.floor)), openings: scene.openings?.filter((opening) => shown.has(opening.floor)) };
}

const serialized = new WeakMap<OrbitScene, string>();
const serialize = (scene: OrbitScene) => {
  let value = serialized.get(scene);
  if (value === undefined) serialized.set(scene, value = JSON.stringify(scene));
  return value;
};
export const sameOrbitScene = (a: OrbitScene, b: OrbitScene): boolean => a === b || serialize(a) === serialize(b);

const HIGHLIGHT = new Color(0x1d6fd1);

export function makeOrbitModel(scene: OrbitScene): Group {
  const model = new Group();
  const edgeMaterial = new LineBasicMaterial({ color: 0x665f55, transparent: true, opacity: 0.45 });
  const shape = (vertices: Vertex[]) => {
    const geometry = new BufferGeometry();
    geometry.setAttribute("position", new Float32BufferAttribute(vertices.flatMap(([x, y, z]) => [x / 1000, z / 1000, -y / 1000]), 3));
    geometry.computeVertexNormals();
    return geometry;
  };
  for (const opening of scene.openings ?? []) {
    const surface = new Mesh(shape(opening.vertices), new MeshLambertMaterial({ color: HIGHLIGHT, transparent: true, opacity: 0, depthWrite: false }));
    surface.name = `${opening.floor} / ${opening.name}`;
    const target: OrbitTarget = { floor: opening.floor, sel: { kind: "opening", name: opening.name } };
    surface.userData = { target };
    model.add(surface);
  }
  for (const mesh of scene.meshes) {
    const geometry = shape(mesh.vertices);
    const color = new Color().setRGB(mesh.color[0] / 255, mesh.color[1] / 255, mesh.color[2] / 255, SRGBColorSpace);
    const surface = new Mesh(geometry, new MeshLambertMaterial({ color, side: mesh.kind === "floor" ? DoubleSide : FrontSide }));
    surface.name = `${mesh.floor} / ${mesh.name}`;
    // 選ぶための札と、強調を外すときに戻す元の色。
    const target: OrbitTarget = { floor: mesh.floor, sel: { kind: mesh.kind === "floor" ? "room" : "wall", name: mesh.name } };
    surface.userData = { target, base: color.clone() };
    model.add(surface);
    model.add(new LineSegments(new EdgesGeometry(geometry, 30), edgeMaterial));
  }
  return model;
}

export const orbitTarget = (object: Object3D): OrbitTarget | null => (object.userData.target as OrbitTarget | undefined) ?? null;

const raycaster = new Raycaster();
export function pickOrbit(model: Group, camera: Camera, x: number, y: number): OrbitTarget | null {
  camera.updateMatrixWorld();
  model.updateMatrixWorld();
  raycaster.setFromCamera(new Vector2(x, y), camera);
  for (const hit of raycaster.intersectObjects(model.children.filter((child) => child instanceof Mesh), false)) {
    const target = orbitTarget(hit.object);
    if (target) return target;
  }
  return null;
}

export function highlightOrbit(model: Group, selected: OrbitTarget | null): number {
  let count = 0;
  for (const child of model.children) {
    if (!(child instanceof Mesh) || Array.isArray(child.material)) continue;
    const target = orbitTarget(child);
    if (!target) continue;
    const on = selected !== null && target.floor === selected.floor && target.sel.kind === selected.sel.kind && target.sel.name === selected.sel.name;
    const material = child.material as MeshLambertMaterial;
    if (on) count++;
    const base = child.userData.base as Color | undefined;
    if (!base) { material.opacity = on ? 0.6 : 0; continue; }
    // 地の色を青へ寄せ、光の当たらない面でも分かるように少し自ら光らせる。外すと両方とも元に戻す。
    material.color.copy(base);
    material.emissive.setHex(0x000000);
    if (on) { material.color.lerp(HIGHLIGHT, 0.6); material.emissive.copy(HIGHLIGHT).multiplyScalar(0.35); }
  }
  return count;
}

export function disposeOrbitModel(model: Group): void {
  const materials = new Set<Material>();
  model.traverse((object) => {
    if (object instanceof Mesh || object instanceof LineSegments) {
      object.geometry.dispose();
      for (const material of Array.isArray(object.material) ? object.material : [object.material]) materials.add(material);
    }
  });
  materials.forEach((material) => material.dispose());
  model.clear();
}

export function fitOrbitCamera(camera: OrthographicCamera, bounds: Box3, aspect: number, from: OrbitFrom): Vector3 {
  const sphere = bounds.getBoundingSphere(new Sphere());
  const radius = Math.max(sphere.radius, 0.1);
  const ratio = Math.max(aspect, 0.01);
  const halfHeight = radius * 1.12 / Math.min(ratio, 1);
  camera.left = -halfHeight * ratio;
  camera.right = halfHeight * ratio;
  camera.top = halfHeight;
  camera.bottom = -halfHeight;
  camera.near = 0.01;
  camera.far = radius * 10;
  camera.zoom = 1;
  const east = from.endsWith("e") ? 1 : -1;
  const south = from.startsWith("s") ? 1 : -1;
  camera.position.copy(sphere.center).add(new Vector3(east * Math.sqrt(3 / 8), 0.5, south * Math.sqrt(3 / 8)).multiplyScalar(radius * 3));
  camera.up.set(0, 1, 0);
  camera.lookAt(sphere.center);
  camera.updateProjectionMatrix();
  camera.updateMatrixWorld();
  return sphere.center;
}
