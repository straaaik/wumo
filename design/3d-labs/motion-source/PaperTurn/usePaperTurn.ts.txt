'use client';

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { animate, useMotionValue, type AnimationPlaybackControls } from 'motion/react';
import { bringToFront, planReceiptSelection } from './stackGeometry';
import type { StackRenderer } from './renderer';

interface PaperPresentation { shownId: string; order: string[]; movingIds: string[] }

/** Selection stays in React; the canvas temporarily moves the actual leaves as a stack. */
export function usePaperTurn(bookRef: RefObject<HTMLDivElement | null>, footerRef: RefObject<HTMLDivElement | null>,
  hostRef: RefObject<HTMLDivElement | null>, wantedId: string, enabled: boolean, ids: string[], bodyKeys: string[], tabOffset: number) {
  const idsKey = JSON.stringify(ids);
  const contentKey = JSON.stringify([bodyKeys, tabOffset]);
  const wanted = useRef({ id: wantedId, contentKey });
  const controller = useRef<(() => void) | null>(null);
  const reveal = useRef<(() => void) | null>(null);
  const progress = useMotionValue(0);
  const [presentation, setPresentation] = useState<PaperPresentation>({ shownId: wantedId, order: ids, movingIds: [] });

  // The HTML visibility is committed before removing the last canvas frame.
  // A separate rAF can run before React's commit and expose an empty frame.
  useLayoutEffect(() => {
    if (!presentation.movingIds.length) reveal.current?.();
  }, [presentation]);

  useEffect(() => {
    wanted.current = { id: wantedId, contentKey };
    controller.current?.();
  }, [wantedId, contentKey]);

  useEffect(() => {
    const bookElement = bookRef.current, hostElement = hostRef.current;
    if (!bookElement || !hostElement || !enabled) return;
    const book: HTMLDivElement = bookElement, host: HTMLDivElement = hostElement;
    const leafIds: string[] = JSON.parse(idsKey);
    const indices = leafIds.map((_, index) => index);
    let disposed = false, preparing = false, playing = false, unavailable = false;
    let committed = wanted.current.id;
    let playingTarget = committed;
    let order = bringToFront(indices, Math.max(0, leafIds.indexOf(committed)));
    let engine: StackRenderer | null = null;
    let controls: AnimationPlaybackControls | undefined;
    let generation = 0, warmTimer = 0, playback = 0;
    let visibleBook = false;
    let dimensions = '', cachedKey = '';
    let cached: Promise<void> | null = null;

    const publish = (shownId: string, moving = false) => {
      if (!disposed) setPresentation({ shownId, order: order.map(index => leafIds[index]), movingIds: moving ? leafIds : [] });
    };
    const finish = (id: string) => {
      playing = false;
      const target = leafIds.indexOf(id);
      if (target >= 0) order = bringToFront(order, target);
      committed = id;
      host.dataset.paperTurnState = 'idle';
      host.dataset.stackOrder = order.map(index => leafIds[index]).join(',');
      publish(id);
      if (wanted.current.id !== committed) void prepare();
      else scheduleWarm();
    };
    const fail = () => {
      if (disposed) return;
      unavailable = true; controls?.stop(); engine?.clear();
      host.dataset.paperTurnRenderer = 'unavailable';
      finish(wanted.current.id);
    };
    const warm = () => {
      const key = wanted.current.contentKey;
      if (cachedKey !== key) { cachedKey = key; cached = null; }
      cached ??= (async () => {
        const token = generation;
        const startedAt = performance.now();
        const loaded = await import('./renderer');
        const keys: string[] = JSON.parse(key)[0];
        const images = await loaded.captureStack(book, footerRef.current?.getBoundingClientRect().height ?? 0, keys);
        if (disposed || token !== generation || key !== wanted.current.contentKey) return;
        const width = Math.max(...images.map(image => image.width));
        const height = Math.max(...images.map(image => image.height));
        const nextDimensions = JSON.stringify(images.map(image => [image.width, image.height]));
        if (nextDimensions !== dimensions) { engine?.dispose(); engine = null; dimensions = nextDimensions; }
        if (engine) engine.updateSnapshots(images);
        else engine = loaded.createStackRenderer(host, width, height, images, fail);
        engine.setActive(leafIds.indexOf(wanted.current.id));
        const firstTurn = planReceiptSelection(order, order[1])!;
        engine.begin(firstTurn, 'reference', 1); engine.render(0); engine.clear();
        host.dataset.paperTurnRenderer = 'webgl';
        if (process.env.NODE_ENV === 'development') {
          host.dataset.paperRasterized = String(images.filter(image => image.rasterized).length);
          host.dataset.paperEmbeddedFonts = String(images[0].embeddedFontCount);
          host.dataset.paperWarmMs = String(Math.round(performance.now() - startedAt));
        }
      })();
      return cached;
    };
    async function prepare() {
      if (disposed || preparing || playing || wanted.current.id === committed) return;
      if (unavailable) { finish(wanted.current.id); return; }
      preparing = true;
      const token = generation;
      const startedAt = performance.now();
      window.clearTimeout(warmTimer);
      host.dataset.paperTurnState = 'preparing';
      try {
        const key = wanted.current.contentKey;
        await warm();
        if (disposed || token !== generation || key !== wanted.current.contentKey || !engine) return;
        const target = wanted.current.id;
        const index = leafIds.indexOf(target);
        if (index < 0 || target === committed) return;
        const turn = planReceiptSelection(order, index);
        if (!turn) return;
        const direction = turn.incoming ? -1 : 1;
        engine.setActive(index);
        if (process.env.NODE_ENV === 'development') host.dataset.paperPrepareMs = String(Math.round(performance.now() - startedAt));
        playingTarget = target;
        playing = true; host.dataset.paperTurnState = 'playing';
        const playbackId = ++playback;
        if (process.env.NODE_ENV === 'development') host.dataset.paperTransitionCount = String(Number(host.dataset.paperTransitionCount || 0) + 1);
        engine.begin(turn, 'reference', direction);
        progress.jump(0); engine.render(0); engine.show();
        host.dataset.stackTurn = '1/1';
        publish(committed, true);
        controls = animate(progress, 1, {
          duration: 0.85, ease: [0.32, 0, 0.24, 1],
          onComplete: () => {
            if (disposed || token !== generation || playbackId !== playback) return;
            playback++;
            engine?.render(1); order = turn.nextOrder;
            finish(target);
          },
        });
        if (wanted.current.id !== target) controls.speed = 2.5;
      } catch { if (!disposed && token === generation) fail(); }
      finally {
        preparing = false;
        if (!disposed && !playing) {
          host.dataset.paperTurnState = 'idle';
          if (wanted.current.id !== committed) void prepare();
        }
      }
    }
    const unsubscribe = progress.on('change', value => {
      if (!playing) return;
      host.dataset.stackProgress = String(Math.round(value * 100));
      engine?.render(value);
    });
    const scheduleWarm = () => {
      window.clearTimeout(warmTimer);
      if (visibleBook && !playing && !preparing && !unavailable) {
        warmTimer = window.setTimeout(() => { if (!playing && !preparing) void warm().catch(fail); }, 180);
      }
    };
    let observedDimensions = `${book.offsetWidth}:${book.offsetHeight}`;
    const resize = new ResizeObserver(() => {
      const nextDimensions = `${book.offsetWidth}:${book.offsetHeight}`;
      if (nextDimensions === observedDimensions) return;
      observedDimensions = nextDimensions; generation++; cached = null;
      controls?.stop(); engine?.dispose(); engine = null; dimensions = '';
      finish(wanted.current.id);
      scheduleWarm();
    });
    resize.observe(book);
    const visible = new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting)) { visibleBook = true; scheduleWarm(); visible.disconnect(); }
    });
    visible.observe(book);
    host.dataset.paperTurnState = 'idle';
    publish(committed);
    reveal.current = () => { if (!disposed && !playing) engine?.clear(); };
    controller.current = () => {
      engine?.setActive(leafIds.indexOf(wanted.current.id));
      if (playing && controls) {
        if (wanted.current.id !== playingTarget) controls.speed = 2.5;
        engine?.render(progress.get());
      }
      else if (wanted.current.id !== committed) void prepare();
      else scheduleWarm();
    };
    return () => {
      disposed = true; generation++; controls?.stop(); unsubscribe(); resize.disconnect(); visible.disconnect();
      engine?.dispose(); controller.current = null; reveal.current = null;
      window.clearTimeout(warmTimer);
      host.style.visibility = 'hidden'; host.dataset.paperTurnState = 'idle';
    };
  }, [bookRef, footerRef, hostRef, enabled, idsKey, progress]);

  const index = ids.indexOf(wantedId);
  const fallbackOrder = index < 0 ? ids : [...ids.slice(index), ...ids.slice(0, index)];
  return enabled && presentation.order.length === ids.length && presentation.order.every(id => ids.includes(id))
    ? presentation : { shownId: wantedId, order: fallbackOrder, movingIds: [] };
}
