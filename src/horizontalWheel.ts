// React 19 callback ref. Leave trackpad gestures, zoom and nested editors alone.
export function horizontalWheel(element: HTMLElement | null) {
  if (!element) return;
  const wheel = (event: WheelEvent) => {
    if (event.target instanceof HTMLElement && event.target.closest('textarea')) return;
    if (event.ctrlKey || event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY) ||
        element.scrollWidth <= element.clientWidth) return;
    const before = element.scrollLeft;
    element.scrollLeft += event.deltaY * (event.deltaMode === 1 ? 20 : 1);
    if (element.scrollLeft !== before) event.preventDefault();
  };
  element.addEventListener('wheel', wheel, { passive: false });
  return () => element.removeEventListener('wheel', wheel);
}
