'use client';

import React, { useEffect, useRef, type HTMLAttributes } from 'react';

/** Sampled semicircles cut the paper itself, including in canvas snapshots. */
const notchPoints = Array.from({ length: 25 }, (_, step) => {
  const angle = step * Math.PI / 24;
  return { x: (12 * Math.sin(angle)).toFixed(3), y: (-12 * Math.cos(angle)).toFixed(3) };
});
const notchY = (y: string) => `calc(var(--paper-notch-y, 50%) + ${y}px)`;
export const PAPER_CONTOUR = `polygon(0 0, 100% 0, ${notchPoints.map(point => `calc(100% - ${point.x}px) ${notchY(point.y)}`).join(', ')}, 100% 100%, 0 100%, ${[...notchPoints].reverse().map(point => `${point.x}px ${notchY(point.y)}`).join(', ')})`;

interface PaperSurfaceProps extends HTMLAttributes<HTMLElement> { as?: 'div' | 'section' | 'span' }

export function PaperSurface({ as: Element = 'div', children, className = '', style, ...props }: PaperSurfaceProps) {
  const surfaceRef = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface) return;
    const perforation = surface.querySelector<HTMLElement>('[data-paper-perforation]');
    const content = surface.firstElementChild;
    if (!perforation) return;
    const update = () => surface.style.setProperty('--paper-notch-y', `${perforation.offsetTop + perforation.offsetHeight / 2}px`);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(surface);
    if (content) observer.observe(content);
    return () => observer.disconnect();
  }, []);
  return <Element ref={node => { surfaceRef.current = node; }} data-paper-surface
    {...props} className={`relative ${className}`} style={{ ...style, clipPath: PAPER_CONTOUR }}>{children}</Element>;
}
