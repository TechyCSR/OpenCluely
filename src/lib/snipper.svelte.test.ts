// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import SnipperOverlay from '../windows/SnipperOverlay.svelte';

describe('SnipperOverlay consecutive captures', () => {
  it('resets captured state cleanly when openTick increments', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onConfirmRegion = vi.fn();
    const state = $state({ tick: 0 });
    const instance = mount(SnipperOverlay, {
      target,
      props: {
        get openTick() {
          return state.tick;
        },
        onConfirmRegion,
        onCancel: vi.fn(),
      },
    });
    flushSync();

    const doDrag = (x1: number, y1: number, x2: number, y2: number) => {
      const box = target.querySelector('.cursor-crosshair') as HTMLDivElement;
      expect(box).not.toBeNull();
      box.dispatchEvent(new PointerEvent('pointerdown', { button: 0, clientX: x1, clientY: y1, bubbles: true }));
      box.dispatchEvent(new PointerEvent('pointermove', { clientX: x2, clientY: y2, bubbles: true }));
      box.dispatchEvent(new PointerEvent('pointerup', { button: 0, clientX: x2, clientY: y2, bubbles: true }));
      flushSync();
    };

    doDrag(10, 10, 210, 160);
    expect(onConfirmRegion).toHaveBeenCalledTimes(1);
    expect(target.querySelector('.cursor-crosshair')).toBeNull();

    state.tick = 1;
    flushSync();
    doDrag(20, 20, 180, 140);
    expect(onConfirmRegion).toHaveBeenCalledTimes(2);

    unmount(instance);
    target.remove();
  });
});
