export interface PaperPoint { x: number; z: number }

/** Integrate the tangent along an inextensible curved sheet, anchored at its left edge.
 * A small phase difference between rows lets one corner lead the other. */
export function writePaperPoint(point: PaperPoint, distance: number, row: number, width: number, progress: number): void {
  if (!(width > 0)) { point.x = 0; point.z = 0; return; }
  const t = Math.max(0, Math.min(1, progress + Math.sin(Math.PI * progress) * (0.5 - row) * 0.12));
  const bend = Math.sin(Math.PI * t) * 1.35;
  const angle = Math.PI * t - bend / 2;
  if (Math.abs(bend) < 0.00001) {
    point.x = Math.cos(angle) * distance;
    point.z = Math.sin(angle) * distance;
  } else {
    const endAngle = angle + bend * distance / width;
    point.x = width / bend * (Math.sin(endAngle) - Math.sin(angle));
    point.z = width / bend * (Math.cos(angle) - Math.cos(endAngle));
  }
}

export function samplePaperPoint(distance: number, row: number, width: number, progress: number): PaperPoint {
  const point = { x: 0, z: 0 };
  writePaperPoint(point, distance, row, width, progress);
  return point;
}
