import * as THREE from 'three';
import { getFontEmbedCSS, toCanvas } from 'html-to-image';
import { createPaperCamera } from './camera';
import { TAB_RAIL_TOP, TAB_RAIL_HEIGHT } from './stackLayout';
import { writeStackPose, writeStackPoint, type StackTurn, type StackPose, type StackAnimation } from './stackGeometry';

export interface StackSnapshot { image: HTMLCanvasElement; color: string; bodyWidth: number; width: number; height?: number }
export interface StackRenderer {
  setActive: (index: number) => void;
  updateSnapshots: (snapshots: StackSnapshot[]) => void;
  begin: (turn: StackTurn, mode: StackAnimation, direction: number) => void;
  show: () => void;
  render: (progress: number) => void;
  clear: () => void;
  dispose: () => void;
}

export interface PaperSnapshot {
  image: HTMLCanvasElement;
  bodyWidth: number;
  width: number;
  height: number;
  color: string;
  rasterized: boolean;
  embeddedFontCount: number;
}
let embeddedFonts: Promise<string> | undefined;
const bodyCache = new WeakMap<HTMLElement, { key: string; image: Promise<HTMLCanvasElement> }>();

function paintTab(context: CanvasRenderingContext2D, tab: HTMLElement, left: number, color: string) {
  const top = Number.parseFloat(tab.style.top) || 0;
  const width = tab.offsetWidth, height = tab.offsetHeight;
  const number = tab.querySelector<HTMLElement>('[data-receipt-tab-number]');
  const label = tab.querySelector<HTMLElement>('[data-receipt-tab-name]');
  if (!number || !label) return;
  context.save();
  context.beginPath(); context.rect(left, TAB_RAIL_TOP, width, TAB_RAIL_HEIGHT); context.clip();
  context.fillStyle = color;
  context.beginPath(); context.roundRect(left, top, width, height, [0, 3, 3, 0]); context.fill();
  const numberStyle = getComputedStyle(number);
  context.font = numberStyle.font; context.fillStyle = numberStyle.color;
  context.textAlign = 'center'; context.textBaseline = 'top';
  context.fillText(number.textContent || '', left + width / 2, top + 8);
  const nameStyle = getComputedStyle(label);
  context.font = nameStyle.font; context.fillStyle = '#404040';
  const available = label.offsetWidth;
  let text = label.textContent || '';
  if (context.measureText(text).width > available) {
    while (text.length && context.measureText(`${text}…`).width > available) text = text.slice(0, -1);
    text += '…';
  }
  context.translate(left + width / 2, top + height / 2 + 8);
  context.rotate(Math.PI / 2); context.textBaseline = 'middle';
  context.fillText(text, 0, 0);
  context.restore();
}

/** One texture contains a receipt AND its own tab, so both bend on the same mesh. */
export async function capturePaperLeaf(leaf: HTMLElement, footerHeight: number, contentKey: string): Promise<PaperSnapshot> {
  const body = leaf.querySelector<HTMLElement>('[data-receipt-sheet]');
  const tab = leaf.querySelector<HTMLElement>('[data-receipt-tab]');
  if (!body) throw new Error('Missing paper surface');
  const { width: bodyWidth, height: bodyHeight } = body.getBoundingClientRect();
  const tabWidth = tab?.offsetWidth ?? 0;
  const width = bodyWidth + tabWidth;
  const height = bodyHeight + footerHeight;
  if (!bodyWidth || !bodyHeight) throw new Error('Paper is not laid out');
  // Next/font/local serves TTF here. Restricting this to WOFF2 removes both font
  // sources from the SVG and silently substitutes browser fonts during a turn.
  embeddedFonts ??= getFontEmbedCSS(body);
  const fontEmbedCSS = await embeddedFonts;
  const embeddedFontCount = (fontEmbedCSS.match(/src:\s*url\(["']?data:/g) ?? []).length;
  if (!embeddedFontCount || Array.from(fontEmbedCSS.matchAll(/url\((["']?)(.*?)\1\)/g)).some(match => !match[2].startsWith('data:'))) {
    throw new Error('Receipt font embedding failed');
  }
  const pixelRatio = Math.min(window.devicePixelRatio || 1, 2);
  const options = { fontEmbedCSS, pixelRatio, style: {
    opacity: '1', visibility: 'visible', transform: 'none', position: 'relative',
    top: '0', left: '0', margin: '0', pointerEvents: 'none',
  } };
  const key = `${bodyWidth}:${bodyHeight}:${pixelRatio}:${contentKey}`;
  let cached = bodyCache.get(body);
  const rasterized = cached?.key !== key;
  if (rasterized) {
    const image = toCanvas(body, { ...options, width: bodyWidth, height: bodyHeight });
    cached = { key, image }; bodyCache.set(body, cached);
    void image.catch(() => { if (bodyCache.get(body)?.image === image) bodyCache.delete(body); });
  }
  const bodyImage = await cached!.image;
  const image = document.createElement('canvas');
  image.width = Math.ceil(width * pixelRatio);
  image.height = Math.ceil(height * pixelRatio);
  const context = image.getContext('2d');
  if (!context) throw new Error('Canvas unavailable');
  context.scale(pixelRatio, pixelRatio);
  context.drawImage(bodyImage, 0, 0, bodyWidth, bodyHeight);
  const color = getComputedStyle(body.querySelector('[data-paper-surface]') ?? body).backgroundColor;
  context.fillStyle = color;
  context.fillRect(0, bodyHeight - 0.5, bodyWidth, footerHeight + 0.5);
  if (tab) paintTab(context, tab, bodyWidth - 1, color);
  return { image, bodyWidth, width, height, color, rasterized, embeddedFontCount };
}

export async function captureStack(book: HTMLElement, footerHeight: number, bodyKeys: string[]): Promise<PaperSnapshot[]> {
  await document.fonts.ready;
  const leaves = Array.from(book.querySelectorAll<HTMLElement>('[data-receipt-leaf]'));
  if (!leaves.length) throw new Error('Missing receipt surfaces');
  return Promise.all(leaves.map((leaf, index) => capturePaperLeaf(leaf, footerHeight, bodyKeys[index])));
}

export function createStackRenderer(host: HTMLElement, width: number, height: number,
  snapshots: StackSnapshot[], onContextLost: () => void): StackRenderer {
  const marginX = Math.max(42, width * 0.2);
  const marginY = 40;
  const viewWidth = width + marginX * 2;
  const viewHeight = height + marginY * 2;
  const renderer = new THREE.WebGLRenderer({ alpha: true, antialias: true });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.setSize(viewWidth, viewHeight);
  renderer.setClearColor(0x000000, 0);
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap;
  Object.assign(host.style, { left: `${-marginX}px`, top: `${-marginY}px`, width: `${viewWidth}px`, height: `${viewHeight}px` });
  renderer.domElement.setAttribute('aria-hidden', 'true');
  host.appendChild(renderer.domElement);
  const contextLost = (event: Event) => { event.preventDefault(); onContextLost(); };
  renderer.domElement.addEventListener('webglcontextlost', contextLost);

  const scene = new THREE.Scene();
  const camera = createPaperCamera(viewWidth, viewHeight);
  const textures: THREE.Texture[] = [];
  function texture(canvas: HTMLCanvasElement) {
    const map = new THREE.CanvasTexture(canvas);
    map.colorSpace = THREE.SRGBColorSpace;
    map.minFilter = THREE.LinearMipmapLinearFilter;
    map.magFilter = THREE.LinearFilter;
    map.anisotropy = Math.min(8, renderer.capabilities.getMaxAnisotropy());
    textures.push(map);
    return map;
  }
  const fronts = snapshots.map(snapshot => texture(snapshot.image));
  const reverseImage = (snapshot: StackSnapshot) => {
    const canvas = document.createElement('canvas');
    canvas.width = snapshot.image.width; canvas.height = snapshot.image.height;
    const context = canvas.getContext('2d');
    if (!context) throw new Error('Paper reverse unavailable');
    context.drawImage(snapshot.image, 0, 0);
    context.globalCompositeOperation = 'source-in';
    context.fillStyle = snapshot.color;
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.globalCompositeOperation = 'source-atop';
    context.globalAlpha = 0.045;
    context.translate(canvas.width, 0); context.scale(-1, 1);
    context.drawImage(snapshot.image, 0, 0);
    return canvas;
  };
  const reverses = snapshots.map(snapshot => texture(reverseImage(snapshot)));
  // All leaves have their own mesh, reverse and masked shadow. Their identities
  // remain stable throughout the cycle; there are no decorative replacement cards.
  const geometries = fronts.map((_, index) => {
    const geometry = new THREE.PlaneGeometry(width, snapshots[index].height ?? height, 20, 32);
    (geometry.getAttribute('position') as THREE.BufferAttribute).setUsage(THREE.DynamicDrawUsage);
    geometry.setAttribute('color', new THREE.BufferAttribute(new Float32Array(geometry.getAttribute('position').count * 3).fill(1), 3).setUsage(THREE.DynamicDrawUsage));
    return geometry;
  });
  const frontMaterials = fronts.map(map => new THREE.MeshBasicMaterial({ map, transparent: true, alphaTest: 0.03, vertexColors: true, side: THREE.FrontSide, shadowSide: THREE.DoubleSide }));
  const activeUniforms = fronts.map(() => ({ value: 0 }));
  frontMaterials.forEach((material, index) => {
    material.onBeforeCompile = shader => {
      shader.uniforms.receiptActiveTab = activeUniforms[index];
      shader.uniforms.receiptTabStart = { value: (snapshots[index].bodyWidth - 1) / width };
      shader.uniforms.receiptTabFade = { value: 12 / width };
      shader.fragmentShader = `uniform float receiptActiveTab;\nuniform float receiptTabStart;\nuniform float receiptTabFade;\n${shader.fragmentShader}`
        .replace('#include <map_fragment>', '#include <map_fragment>\nfloat tabBlend = clamp((vMapUv.x - receiptTabStart) / receiptTabFade, 0.0, 1.0);\ndiffuseColor.rgb *= mix(1.0, 0.755, receiptActiveTab * tabBlend);');
    };
    material.customProgramCacheKey = () => 'receipt-active-tab-v2';
  });
  const backMaterials = reverses.map(map => new THREE.MeshBasicMaterial({ map, transparent: true, alphaTest: 0.03, vertexColors: true, side: THREE.BackSide }));
  const shadowMaterials = fronts.map(map => {
    const material = new THREE.ShadowMaterial({ opacity: 0.22, depthWrite: false });
    // ShadowMaterial has no alphaMap. Sample the receipt's alpha in its shader,
    // so shadows cannot fill the notches or the empty area around its own tab.
    material.onBeforeCompile = shader => {
      shader.uniforms.receiptPaperMask = { value: map };
      shader.vertexShader = `varying vec2 vReceiptPaperUV;\n${shader.vertexShader}`
        .replace('#include <begin_vertex>', '#include <begin_vertex>\nvReceiptPaperUV = uv;');
      shader.fragmentShader = `uniform sampler2D receiptPaperMask;\nvarying vec2 vReceiptPaperUV;\n${shader.fragmentShader}`
        .replace('gl_FragColor = vec4( color, opacity * ( 1.0 - getShadowMask() ) );',
          'float paperAlpha = texture2D(receiptPaperMask, vReceiptPaperUV).a; if (paperAlpha < 0.03) discard; gl_FragColor = vec4(color, paperAlpha * opacity * (1.0 - getShadowMask()));');
    };
    material.customProgramCacheKey = () => 'receipt-shadow-alpha-v1';
    return material;
  });
  const leaves = geometries.map((geometry, index) => {
    const front = new THREE.Mesh(geometry, frontMaterials[index]);
    const back = new THREE.Mesh(geometry, backMaterials[index]);
    const shadow = new THREE.Mesh(geometry, shadowMaterials[index]);
    shadow.receiveShadow = true;
    front.frustumCulled = back.frustumCulled = shadow.frustumCulled = false;
    const group = new THREE.Group(); group.rotation.order = 'ZYX';
    shadow.position.z = 0.08; group.add(front, back, shadow); scene.add(group);
    return { group, geometry, front, shadow, bend: NaN };
  });
  const floorGeometry = new THREE.PlaneGeometry(viewWidth, viewHeight);
  const floorMaterial = new THREE.ShadowMaterial({ opacity: 0.2, depthWrite: false });
  const floor = new THREE.Mesh(floorGeometry, floorMaterial);
  floor.position.z = -snapshots.length * 12 - 9; floor.receiveShadow = true; scene.add(floor);
  const light = new THREE.DirectionalLight(0xffffff, 1);
  light.position.set(-width * 0.8, height * 0.7, 1600);
  light.castShadow = true;
  light.shadow.mapSize.set(1024, 1024); light.shadow.radius = 5;
  Object.assign(light.shadow.camera, { left: -viewWidth, right: viewWidth, top: viewHeight, bottom: -viewHeight, near: 1, far: 3000 });
  light.shadow.bias = -0.0003; light.shadow.normalBias = 0.2;
  scene.add(light, light.target);
  let turn: StackTurn = { order: [0, 1, 2], nextOrder: [1, 2, 0], moving: 0, incoming: false };
  let mode: StackAnimation = 'reference';
  let direction = 1;
  const point = { x: 0, y: 0, z: 0 };
  const pose: StackPose = { x: 0, y: 0, z: 0, rx: 0, ry: 0, rz: 0, scale: 1, bend: 0 };
  const measureFrames = process.env.NODE_ENV === 'development';
  const frameGaps = new Float32Array(180);
  let frameCount = 0, lastFrameAt = 0;

  return {
    setActive(index) {
      for (let leaf = 0; leaf < activeUniforms.length; leaf++) activeUniforms[leaf].value = leaf === index ? 1 : 0;
    },
    updateSnapshots(images) {
      for (let index = 0; index < images.length; index++) {
        fronts[index].image = images[index].image; fronts[index].needsUpdate = true;
        reverses[index].image = reverseImage(images[index]); reverses[index].needsUpdate = true;
      }
    },
    begin(nextTurn, nextMode, nextDirection) {
      turn = nextTurn; mode = nextMode; direction = nextDirection;
      frameCount = 0; lastFrameAt = 0;
      host.dataset.stackMoving = String(turn.moving);
      host.dataset.stackMode = mode;
    },
    show() {
      host.style.visibility = 'visible';
    },
    render(progress) {
      if (measureFrames) {
        const now = performance.now();
        if (lastFrameAt && progress > 0 && progress < 1 && frameCount < frameGaps.length) frameGaps[frameCount++] = now - lastFrameAt;
        lastFrameAt = now;
      }
      for (let index = 0; index < leaves.length; index++) {
        const leaf = leaves[index];
        leaf.front.castShadow = index === turn.moving;
        leaf.shadow.visible = index !== turn.moving;
        writeStackPose(pose, turn, index, width, height, progress, mode, direction);
        const leafHeight = snapshots[index].height ?? height;
        leaf.group.position.set(pose.x, pose.y + (height - leafHeight) / 2, pose.z);
        leaf.group.rotation.set(pose.rx, pose.ry, pose.rz, 'ZYX');
        leaf.group.scale.setScalar(pose.scale);
        if (leaf.bend !== pose.bend) {
          const positions = leaf.geometry.getAttribute('position') as THREE.BufferAttribute;
          const uv = leaf.geometry.getAttribute('uv') as THREE.BufferAttribute;
          for (let vertex = 0; vertex < positions.count; vertex++) {
            writeStackPoint(point, uv.getX(vertex), 1 - uv.getY(vertex), width, leafHeight, pose.bend, mode === 'roll');
            positions.setXYZ(vertex, point.x, point.y, point.z);
          }
          positions.needsUpdate = true; leaf.geometry.computeVertexNormals();
          if (pose.bend === 0 && leaf.bend !== 0) {
            (leaf.geometry.getAttribute('color') as THREE.BufferAttribute).array.fill(1);
            (leaf.geometry.getAttribute('color') as THREE.BufferAttribute).needsUpdate = true;
          }
          leaf.bend = pose.bend;
        }
        const normals = leaf.geometry.getAttribute('normal') as THREE.BufferAttribute;
        const colors = leaf.geometry.getAttribute('color') as THREE.BufferAttribute;
        const depth = Math.min(3, turn.order.indexOf(index)) * (1 - progress) + Math.min(3, turn.nextOrder.indexOf(index)) * progress;
        // CSS brightness acts on sRGB; material colors multiply linear pixels.
        // Match the resting HTML shading so the handoff does not brighten/dim.
        const lighting = Math.pow((1 - depth * 0.065) * (1 - Math.abs(Math.sin(pose.ry)) * 0.12), 2.2);
        if (pose.bend === 0) {
          frontMaterials[index].color.setScalar(lighting); backMaterials[index].color.setScalar(lighting);
        } else {
          frontMaterials[index].color.setScalar(1); backMaterials[index].color.setScalar(1);
          for (let vertex = 0; vertex < colors.count; vertex++) {
            const shade = lighting * (0.75 + 0.25 * Math.abs(normals.getZ(vertex)));
            colors.setXYZ(vertex, shade, shade, shade);
          }
          colors.needsUpdate = true;
        }
      }
      renderer.render(scene, camera);
    },
    clear() {
      host.style.visibility = 'hidden'; renderer.clear();
      if (measureFrames && frameCount) {
        const sorted = Array.from(frameGaps.slice(0, frameCount)).sort((a, b) => a - b);
        host.dataset.paperFrameCount = String(frameCount);
        host.dataset.paperFrameP95Ms = String(Math.round(sorted[Math.floor((sorted.length - 1) * 0.95)]));
        host.dataset.paperMaxFrameGapMs = String(Math.round(sorted.at(-1)!));
      }
    },
    dispose() {
      renderer.domElement.removeEventListener('webglcontextlost', contextLost);
      for (const map of textures) map.dispose();
      for (const material of [...frontMaterials, ...backMaterials, ...shadowMaterials]) material.dispose();
      for (const geometry of geometries) geometry.dispose();
      floorMaterial.dispose(); floorGeometry.dispose(); light.shadow.map?.dispose();
      renderer.dispose(); renderer.forceContextLoss(); renderer.domElement.remove();
    },
  };
}
