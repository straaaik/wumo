export const PAPER_DEPTH_X = 4;
export const PAPER_DEPTH_Y = 2;
export const RECEIPT_STACK_INSET = 3 * PAPER_DEPTH_X;
export const RECEIPT_STACK_COLUMN_WIDTH = 360 + RECEIPT_STACK_INSET + 40;
export const TAB_RAIL_TOP = 12;
export const TAB_RAIL_HEIGHT = 520;

/** Compact titles shrink with the stack, then scroll at a readable minimum. */
export function receiptTabLayout(count: number) {
  const gap = 8;
  const height = Math.max(56, Math.min(136,
    Math.floor((TAB_RAIL_HEIGHT - (count - 1) * gap - 3 * PAPER_DEPTH_Y) / Math.max(1, count))));
  const step = height + gap;
  const maxScroll = Math.max(0, count * height + Math.max(0, count - 1) * gap + 3 * PAPER_DEPTH_Y - TAB_RAIL_HEIGHT);
  return { height, step, maxScroll };
}
