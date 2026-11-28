import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

const INTERACTIVE_TAGS = new Set([
  'A',
  'BUTTON',
  'INPUT',
  'SELECT',
  'TEXTAREA',
  'LABEL',
  'SUMMARY',
  'OPTION',
]);

const INTERACTIVE_ROLES = new Set([
  'button',
  'link',
  'menuitem',
  'tab',
  'checkbox',
  'radio',
  'switch',
  'option',
  'listbox',
]);

function isExplicitlyNonDraggable(el: Element): boolean {
  return (
    el.hasAttribute('data-no-drag') ||
    el.getAttribute('data-hud-drag') === 'false' ||
    el.getAttribute('data-tauri-drag-region') === 'false'
  );
}

/** Returns true when a click originated inside an interactive control that should handle input itself. */
export function isInteractiveDragTarget(
  target: EventTarget | null,
  boundary: Element | null = null
): boolean {
  let node: Node | null = target instanceof Node ? target : null;
  while (node) {
    if (node instanceof Element) {
      if (isExplicitlyNonDraggable(node)) {
        return true;
      }
      if (INTERACTIVE_TAGS.has(node.tagName.toUpperCase())) {
        return true;
      }
      const role = node.getAttribute('role');
      if (role && INTERACTIVE_ROLES.has(role)) {
        return true;
      }
      const editable = node.getAttribute('contenteditable');
      if (editable !== null && editable !== 'false') {
        return true;
      }
      const tabIndex = node.getAttribute('tabindex');
      if (tabIndex !== null && tabIndex !== '-1') {
        return true;
      }
      if (boundary && node === boundary) {
        break;
      }
    }
    node = node.parentNode;
  }
  return false;
}

/** Starts native overlay dragging without stealing OS foreground focus on Windows. */
export async function startNativeWindowDrag(): Promise<void> {
  try {
    await invoke('begin_window_drag');
  } catch {
    await getCurrentWindow().startDragging();
  }
}

/** MouseDown handler shared across HUD headers and toolbars to trigger smooth window dragging. */
export function handleDragRegionMouseDown(
  event: MouseEvent,
  startDrag: () => Promise<void> | void = startNativeWindowDrag
): boolean {
  if (event.button !== 0) {
    return false;
  }
  const boundary = event.currentTarget instanceof Element ? event.currentTarget : null;
  if (isInteractiveDragTarget(event.target, boundary)) {
    return false;
  }
  event.preventDefault();
  void startDrag();
  return true;
}
