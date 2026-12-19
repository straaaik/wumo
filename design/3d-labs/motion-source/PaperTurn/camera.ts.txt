import { OrthographicCamera } from 'three';

/** Depth orders the leaves without changing their apparent paper dimensions. */
export function createPaperCamera(width: number, height: number) {
  const camera = new OrthographicCamera(-width / 2, width / 2, height / 2, -height / 2, 1, 10000);
  camera.position.z = 5000;
  camera.updateMatrixWorld();
  return camera;
}
