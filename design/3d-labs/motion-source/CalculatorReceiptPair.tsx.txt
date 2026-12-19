'use client';

import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { motion, useMotionValue, useReducedMotion, useScroll, useSpring, useTransform } from 'motion/react';

/** The two receipts share one bounded scroll offset without measuring during scroll. */
export function CalculatorReceiptPair({ children, className }: { children: ReactNode; className: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const enabled = useMotionValue(false);
  const start = useMotionValue(0);
  const distance = useMotionValue(0);
  const { scrollY } = useScroll();
  const reducedMotion = useReducedMotion();
  const target = useTransform(() => enabled.get()
    ? Math.max(0, Math.min(distance.get(), scrollY.get() - start.get())) : 0);
  const smooth = useSpring(target, { stiffness: 180, damping: 30, mass: 0.65, skipInitialAnimation: true });
  const y = useTransform(() => enabled.get()
    ? Math.max(0, Math.min(distance.get(), reducedMotion ? target.get() : smooth.get())) : 0);

  useLayoutEffect(() => {
    const pair = ref.current;
    const workspace = pair?.parentElement;
    if (!pair || !workspace) return;
    const media = window.matchMedia('(min-width: 80rem)');
    const update = () => {
      if (!media.matches) { enabled.set(false); smooth.jump(0); return; }
      const bounds = workspace.getBoundingClientRect();
      const height = pair.offsetHeight;
      // A tall receipt must still expose its lower actions inside the viewport.
      const top = Math.min(20, window.innerHeight - height - 20);
      start.set(bounds.top + window.scrollY - top);
      distance.set(Math.max(0, bounds.height - height));
      enabled.set(true);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(workspace);
    observer.observe(pair);
    const consoleElement = workspace.closest('fieldset')?.parentElement;
    if (consoleElement) observer.observe(consoleElement);
    window.addEventListener('resize', update);
    media.addEventListener('change', update);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', update);
      media.removeEventListener('change', update);
    };
  }, [distance, enabled, smooth, start]);

  return <motion.div ref={ref} data-receipt-pair className={className} style={{ y }}>{children}</motion.div>;
}
