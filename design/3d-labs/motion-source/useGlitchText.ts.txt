'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { animate, useReducedMotion } from 'motion/react';

/**
 * Glitch glyphs pool: tech symbols, digits, hex, and cyber characters.
 * NOTE: Explicitly excludes '[' and ']' so brackets are never part of the glitch text.
 */
const GLITCH_GLYPHS = '0123456789!#%&*+-=_~?/<>;:ABCDEFXYZ';

/**
 * Generates scrambled text based on normalized animation progress [0..1].
 * - For progress < 0.12: all characters glitch out.
 * - For progress >= 0.12: characters progressively resolve back from left to right.
 * - At progress >= 1: 100% resolved back to originalText.
 */
export function scrambleText(originalText: string, progress: number): string {
  if (progress >= 1) return originalText;

  const resolveRatio = Math.max(0, (progress - 0.12) / 0.88);
  const resolvedCount = Math.floor(resolveRatio * (originalText.length + 1));

  return originalText
    .split('')
    .map((char, index) => {
      if (char === ' ') return ' ';
      if (index < resolvedCount) return char;
      const randomIndex = Math.floor(Math.random() * GLITCH_GLYPHS.length);
      return GLITCH_GLYPHS[randomIndex];
    })
    .join('');
}

export interface UseGlitchTextOptions {
  duration?: number;
}

/**
 * Hook to trigger a sci-fi glitch text scramble effect on hover.
 * Resolves smoothly back to the original text.
 * Provides reset() to instantly return to original text on mouse leave.
 */
export function useGlitchText(text: string, options: UseGlitchTextOptions = {}) {
  const { duration = 2.0 } = options;
  const [frame, setFrame] = useState({ source: text, value: text });
  const displayText = frame.source === text ? frame.value : text;
  const shouldReduceMotion = useReducedMotion();
  const animationRef = useRef<ReturnType<typeof animate> | null>(null);
  const lastUpdateRef = useRef<number>(0);

  // Clean up animation on unmount
  useEffect(() => {
    return () => {
      animationRef.current?.stop();
    };
  }, []);

  const trigger = useCallback(() => {
    if (shouldReduceMotion) return;

    animationRef.current?.stop();
    lastUpdateRef.current = 0;

    animationRef.current = animate(0, 1, {
      duration,
      ease: [0.16, 1, 0.3, 1], // Meridian deceleration curve for smooth transition
      onUpdate: (progress) => {
        if (progress >= 1) {
          setFrame({ source: text, value: text });
          return;
        }

        const now = performance.now();
        // Throttle glyph scrambling to ~60ms intervals for a smooth, readable cadence
        if (now - lastUpdateRef.current < 60) {
          return;
        }
        lastUpdateRef.current = now;

        setFrame({ source: text, value: scrambleText(text, progress) });
      },
      onComplete: () => {
        setFrame({ source: text, value: text });
      },
    });
  }, [text, shouldReduceMotion, duration]);

  const reset = useCallback(() => {
    animationRef.current?.stop();
    setFrame({ source: text, value: text });
  }, [text]);

  return { displayText, trigger, reset };
}
