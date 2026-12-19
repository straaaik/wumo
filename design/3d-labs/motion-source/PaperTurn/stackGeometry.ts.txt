import { PAPER_DEPTH_X, PAPER_DEPTH_Y } from './stackLayout';

export type StackAnimation = 'reference' | 'left' | 'fan' | 'roll';

export interface StackPoint { x: number; y: number; z: number }
export interface StackPose extends StackPoint { rx: number; ry: number; rz: number; scale: number; bend: number }
export interface StackTurn { order: number[]; nextOrder: number[]; moving: number; incoming: boolean }

export function bringToFront(order: readonly number[], index: number): number[] {
  const position = order.indexOf(index);
  if (position < 0) throw new Error('Receipt is missing from the stack');
  // Keep the circular order when a comparison mounts or a turn is skipped.
  return [...order.slice(position), ...order.slice(0, position)];
}

/** A click moves one sheet, even when the selected receipt is deeply buried. */
export function planReceiptSelection(order: readonly number[], target: number): StackTurn | null {
  const position = order.indexOf(target);
  if (position < 0) throw new Error('Receipt is missing from the stack');
  if (position === 0) return null;
  if (position === 1) return { order: [...order], nextOrder: [...order.slice(1), order[0]], moving: order[0], incoming: false };
  return { order: [...order], nextOrder: [target, ...order.filter(index => index !== target)], moving: target, incoming: true };
}

/** Selection travels through adjacent physical turns, never teleports a buried sheet. */
export function planStackTurns(order: readonly number[], target: number, direction: number, cycle = false): StackTurn[] {
  if (!order.includes(target)) throw new Error('Receipt is missing from the stack');
  const turns: StackTurn[] = [];
  let current = [...order];
  while ((current[0] !== target || (cycle && turns.length === 0)) && turns.length < order.length) {
    const incoming = direction < 0;
    const moving = incoming ? current[current.length - 1] : current[0];
    const nextOrder = incoming ? [moving, ...current.slice(0, -1)] : [...current.slice(1), moving];
    turns.push({ order: current, nextOrder, moving, incoming });
    current = nextOrder;
  }
  return turns;
}

function smooth(value: number): number {
  const p = Math.max(0, Math.min(1, value));
  return p * p * (3 - 2 * p);
}

export function writeRestPose(pose: StackPose, rank: number): void {
  const depth = rank;
  rank = Math.min(rank, 3);
  pose.x = -rank * PAPER_DEPTH_X; pose.y = -rank * PAPER_DEPTH_Y; pose.z = -depth * 12;
  pose.rx = pose.ry = pose.rz = pose.bend = 0; pose.scale = 1;
}

/** The reference's side loop: leave the front, turn edge-on outside the pile,
 * cross behind it, then return underneath. Every other leaf advances one slot. */
export function writeStackPose(pose: StackPose, turn: StackTurn, index: number, width: number, height: number,
  progress: number, mode: StackAnimation, direction: number): void {
  const p = Math.max(0, Math.min(1, progress));
  const oldRank = turn.order.indexOf(index), newRank = turn.nextOrder.indexOf(index);
  const shift = smooth((p - 0.08) / 0.84);
  writeRestPose(pose, oldRank + (newRank - oldRank) * shift);
  if (p === 0 || p === 1) { writeRestPose(pose, p === 0 ? oldRank : newRank); return; }
  const pulse = Math.sin(Math.PI * p);
  const sign = (direction < 0 ? -1 : 1) * (mode === 'left' ? -1 : 1);
  if (index !== turn.moving) {
    if (mode === 'fan') {
      pose.x -= pulse * (Math.min(newRank, 1) + 1) * 5;
      pose.y += pulse * (newRank === 0 ? 22 : -16);
      pose.rz += sign * pulse * (newRank % 2 === 0 ? -0.11 : 0.11);
      pose.rx = pulse * 0.045;
      pose.z += pulse * (newRank === 0 ? 46 : 10);
      pose.scale = 1 - pulse * 0.14;
    } else {
      pose.x -= pulse * (oldRank + 1) * 1.05;
      pose.y += pulse * (newRank + 1) * 3.15;
      pose.rz += sign * pulse * (oldRank + 1) * 0.0063;
      pose.rx = pulse * 0.012;
      pose.z += pulse * 14;
      if (mode === 'roll') {
        pose.y += pulse * height * 0.04;
        pose.scale = 1 - pulse * 0.05;
      }
    }
    return;
  }
  const travel = turn.incoming ? 1 - p : p;
  const wave = Math.sin(Math.PI * travel);
  const edge = Math.pow(wave, 0.72);
  if (mode === 'roll') {
    // A vertical loop is visibly different from the reference's horizontal loop.
    // Paper crosses below the stack edge-on, then returns behind the lower leaf.
    pose.x += sign * width * 0.02 * wave;
    pose.y -= height * 0.455 * wave;
    pose.z += height * 0.65 * Math.sin(2 * Math.PI * travel);
    pose.rx = edge * 1.56;
    pose.rz -= sign * wave * 0.018;
    pose.scale = 1 - wave * 0.2;
    pose.bend = wave * 0.7;
    return;
  }
  // Turn edge-on at the widest part of the loop to keep the portrait compact.
  pose.x += sign * width * (mode === 'fan' ? 0.49 : 0.54) * wave;
  pose.z += width * 0.65 * Math.sin(2 * Math.PI * travel);
  pose.ry = sign * edge * 1.48;
  pose.rz += -sign * wave * (mode === 'fan' ? 0.095 : 0.028);
  pose.scale = mode === 'fan' ? 1 - wave * 0.16 : 1;
  pose.y -= wave * height * 0.012;
  pose.rx = wave * 0.035;
}

export function writeStackPoint(point: StackPoint, u: number, v: number, width: number, height: number, bend: number,
  vertical = false): void {
  point.x = (u - 0.5) * width;
  point.y = (0.5 - v) * height;
  if (Math.abs(bend) < 0.00001) { point.z = 0; return; }
  const extent = vertical ? height : width;
  const distance = vertical ? point.y : point.x;
  const radius = extent / bend;
  if (vertical) point.y = radius * Math.sin(distance / radius);
  else point.x = radius * Math.sin(distance / radius);
  point.z = radius * (1 - Math.cos(distance / radius) - (1 - Math.cos(bend / 2)) / 2);
}
