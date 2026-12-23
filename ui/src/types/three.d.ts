declare module "*.css";
/** Whatever the 3D library makes: its types are not kept here. */
declare class Thing { constructor(...a: any[]); [k: string]: any; }
declare module "three" {
  export const AdditiveBlending: any;
  export const DynamicDrawUsage: any;
  export const NormalBlending: any;
  export class BufferAttribute extends Thing {}
  export class BufferGeometry extends Thing {}
  export class CanvasTexture extends Thing {}
  export class Color extends Thing {}
  export class Euler extends Thing {}
  export class LineSegments extends Thing {}
  export class Matrix4 extends Thing {}
  export class PerspectiveCamera extends Thing {}
  export class Points extends Thing {}
  export class Scene extends Thing {}
  export class ShaderMaterial extends Thing {}
  export class Sprite extends Thing {}
  export class SpriteMaterial extends Thing {}
  export class Texture extends Thing {}
  export class Vector3 extends Thing {}
  export class WebGLRenderer extends Thing {}
}
declare module "three/*" {
  export class OrbitControls extends Thing {}
}
