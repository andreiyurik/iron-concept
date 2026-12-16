export function nextIndex(key: string, current: number, enabled: boolean[]): number | null {
  const count = enabled.length;
  const forward = key === 'ArrowRight' || key === 'ArrowDown';
  const backward = key === 'ArrowLeft' || key === 'ArrowUp';
  if (key === 'Home' || key === 'End') {
    const edge = key === 'Home' ? enabled.findIndex(Boolean) : enabled.lastIndexOf(true);
    return edge < 0 ? null : edge;
  }
  if (!forward && !backward) return null;
  for (let step = 1; step <= count; step += 1) {
    const candidate = (current + (forward ? step : -step) + count * step) % count;
    if (enabled[candidate]) return candidate;
  }
  return null;
}
