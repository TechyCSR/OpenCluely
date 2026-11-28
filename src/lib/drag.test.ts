// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { handleDragRegionMouseDown, isInteractiveDragTarget } from './drag';

describe('isInteractiveDragTarget', () => {
  it('blocks dragging for buttons, SVG icons inside buttons, inputs, and data-no-drag subtrees', () => {
    const header = document.createElement('div');
    const button = document.createElement('button');
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    svg.appendChild(path);
    button.appendChild(svg);

    const noDrag = document.createElement('div');
    noDrag.setAttribute('data-no-drag', '');
    const innerSpan = document.createElement('span');
    noDrag.appendChild(innerSpan);

    const input = document.createElement('input');
    header.append(button, noDrag, input);

    expect(isInteractiveDragTarget(path, header)).toBe(true);
    expect(isInteractiveDragTarget(innerSpan, header)).toBe(true);
    expect(isInteractiveDragTarget(input, header)).toBe(true);
  });

  it('allows dragging on plain headers, title spans, LEDs, and decorative SVGs', () => {
    const header = document.createElement('div');
    const gripSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    const title = document.createElement('span');
    title.textContent = 'OpenCluely Deck';
    header.append(gripSvg, title);

    expect(isInteractiveDragTarget(header, header)).toBe(false);
    expect(isInteractiveDragTarget(gripSvg, header)).toBe(false);
    expect(isInteractiveDragTarget(title, header)).toBe(false);
  });
});

describe('handleDragRegionMouseDown', () => {
  it('starts window drag on primary click over non-interactive header children', () => {
    const header = document.createElement('div');
    const label = document.createElement('h1');
    header.appendChild(label);

    const startDrag = vi.fn();
    const evt = new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true });
    Object.defineProperty(evt, 'currentTarget', { value: header });
    Object.defineProperty(evt, 'target', { value: label });

    const started = handleDragRegionMouseDown(evt, startDrag);
    expect(started).toBe(true);
    expect(evt.defaultPrevented).toBe(true);
    expect(startDrag).toHaveBeenCalledTimes(1);
  });

  it('ignores non-primary clicks and interactive button clicks', () => {
    const header = document.createElement('div');
    const closeBtn = document.createElement('button');
    header.appendChild(closeBtn);

    const startDrag = vi.fn();

    const rightClick = new MouseEvent('mousedown', { button: 2, bubbles: true, cancelable: true });
    Object.defineProperty(rightClick, 'currentTarget', { value: header });
    Object.defineProperty(rightClick, 'target', { value: header });
    expect(handleDragRegionMouseDown(rightClick, startDrag)).toBe(false);

    const btnClick = new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true });
    Object.defineProperty(btnClick, 'currentTarget', { value: header });
    Object.defineProperty(btnClick, 'target', { value: closeBtn });
    expect(handleDragRegionMouseDown(btnClick, startDrag)).toBe(false);
    expect(startDrag).not.toHaveBeenCalled();
  });
});
