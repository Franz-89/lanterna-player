import React, { useLayoutEffect, useRef, useState } from 'react';
import { cancelRender, continueRender, delayRender, staticFile } from 'remotion';
import * as THREE from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';

export interface LanternModelProps {
  width: number;
  height: number;
  /** Turntable angle in degrees. */
  yaw: number;
  /** Camera height above the horizon in degrees. */
  pitch: number;
  /** 0 = Glow layer off, 1 = on. */
  glow: number;
  wireframe: boolean;
  /** Fraction of the picture height the model fills. */
  fill?: number;
  /** Camera zoom, as the wheel zoom of the app: 1 shows the whole model. */
  zoom?: number;
  /** 0 keeps the view centred on the post, 1 centres it on the lamp. */
  focus?: number;
  /** Moves the centred point on the picture, in pixels. */
  shiftX?: number;
  shiftY?: number;
}

interface Rig {
  renderer: THREE.WebGLRenderer;
  scene: THREE.Scene;
  camera: THREE.PerspectiveCamera;
  model: THREE.Object3D;
  materials: THREE.MeshStandardMaterial[];
  lamp: THREE.PointLight;
  radius: number;
  center: THREE.Vector3;
  lampLocal: THREE.Vector3;
}

/** The Khronos Lantern (CC0), lit like the app lights a model: sky and ground ambient, a key from up and left, a weak fill. */
export const LanternModel: React.FC<LanternModelProps> = ({ width, height, yaw, pitch, glow, wireframe, fill = 0.8, zoom = 1, focus = 0, shiftX = 0, shiftY = 0 }) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rig = useRef<Rig | null>(null);
  const haloRef = useRef<HTMLDivElement>(null);
  const [handle] = useState(() => delayRender('lantern model'));
  const released = useRef(false);
  const [ready, setReady] = useState(false);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true, preserveDrawingBuffer: true });
    renderer.setPixelRatio(1);
    renderer.setSize(width, height, false);
    renderer.setClearColor(0x000000, 0);
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.toneMapping = THREE.NoToneMapping;

    const scene = new THREE.Scene();
    const pmrem = new THREE.PMREMGenerator(renderer);
    scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
    scene.environmentIntensity = 0.55;
    scene.add(new THREE.HemisphereLight(0xdfe6ff, 0x3a2a1c, 0.55));
    const key = new THREE.DirectionalLight(0xfff1dc, 2.6);
    key.position.set(-6, 9, 8);
    scene.add(key);
    const fillLight = new THREE.DirectionalLight(0x8fa6d8, 0.5);
    fillLight.position.set(8, 1, 4);
    scene.add(fillLight);

    const camera = new THREE.PerspectiveCamera(28, width / height, 0.1, 500);

    new GLTFLoader().load(
      staticFile('models/lantern.glb'),
      (gltf) => {
        const model = gltf.scene;
        scene.add(model);
        const box = new THREE.Box3().setFromObject(model);
        const center = box.getCenter(new THREE.Vector3());
        const radius = box.getSize(new THREE.Vector3()).y / 2;
        const materials: THREE.MeshStandardMaterial[] = [];
        model.traverse((o) => {
          const mesh = o as THREE.Mesh;
          if (mesh.isMesh) {
            const m = mesh.material as THREE.MeshStandardMaterial;
            if (!materials.includes(m)) materials.push(m);
          }
        });
        // A warm light where the lamp glass is, so the cage and the post catch it when Glow is on.
        const lampMesh = model.getObjectByName('LanternPole_Lantern');
        const lampBox = lampMesh ? new THREE.Box3().setFromObject(lampMesh) : box;
        const lampPos = lampBox.getCenter(new THREE.Vector3());
        const lamp = new THREE.PointLight(0xffa24a, 0, 0, 1.6);
        model.add(lamp);
        model.worldToLocal(lampPos);
        lamp.position.copy(lampPos);
        rig.current = { renderer, scene, camera, model, materials, lamp, radius, center, lampLocal: lampPos.clone() };
        setReady(true);
      },
      undefined,
      (err) => cancelRender(err),
    );

    return () => {
      renderer.dispose();
      rig.current = null;
    };
  }, [width, height]);

  useLayoutEffect(() => {
    const r = rig.current;
    if (!ready || !r) return;
    const { renderer, scene, camera, model, materials, lamp, radius, center, lampLocal } = r;
    model.rotation.y = (yaw * Math.PI) / 180;
    // vertical field 28 deg: the model height 2r fills `fill` of the picture
    const dist = radius / Math.tan((14 * Math.PI) / 180) / fill / zoom;
    const p = (pitch * Math.PI) / 180;
    model.updateMatrixWorld(true);
    // look at the post axis, a little above the middle of the box (the lamp swings around it),
    // and move toward the lamp as the view zooms in
    const lampWorld = lampLocal.clone().applyMatrix4(model.matrixWorld);
    const target = new THREE.Vector3(0, center.y + radius * 0.3, 0).lerp(lampWorld, focus);
    camera.position.set(target.x, target.y + Math.sin(p) * dist, target.z + Math.cos(p) * dist);
    camera.lookAt(target);
    camera.setViewOffset(width, height, -shiftX, -shiftY, width, height);
    camera.updateMatrixWorld(true);
    const lampScreen = lampLocal.clone().applyMatrix4(model.matrixWorld).project(camera);
    if (haloRef.current) {
      const hx = (lampScreen.x * 0.5 + 0.5) * width;
      const hy = (-lampScreen.y * 0.5 + 0.5) * height;
      haloRef.current.style.transform = `translate(${hx - 560}px, ${hy - 560}px)`;
      haloRef.current.style.opacity = String(glow);
    }
    for (const m of materials) {
      m.wireframe = wireframe;
      m.emissiveIntensity = glow;
    }
    lamp.intensity = glow * 90;
    renderer.render(scene, camera);
    if (!released.current) {
      released.current = true;
      continueRender(handle);
    }
  }, [ready, yaw, pitch, glow, wireframe, fill, zoom, focus, shiftX, shiftY, handle, width, height]);

  return (
    <>
      <div
        ref={haloRef}
        style={{
          position: 'absolute',
          left: 0,
          top: 0,
          width: 1120,
          height: 1120,
          borderRadius: '50%',
          background:
            'radial-gradient(circle, rgba(255,170,70,0.40) 0%, rgba(255,135,32,0.16) 30%, rgba(255,135,32,0.05) 52%, rgba(255,135,32,0) 70%)',
          pointerEvents: 'none',
        }}
      />
      <canvas ref={canvasRef} width={width} height={height} style={{ position: 'absolute', inset: 0, width, height }} />
    </>
  );
};
