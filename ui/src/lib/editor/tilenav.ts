export function neighbour(all: readonly HTMLElement[], from: HTMLElement, key: string): HTMLElement | null {
  const at = all.indexOf(from);
  if (key === 'ArrowRight') return all[at + 1] ?? null;
  if (key === 'ArrowLeft') return all[at - 1] ?? null;
  if (key === 'Home') return all[0] ?? null;
  if (key === 'End') return all.at(-1) ?? null;
  const here = from.getBoundingClientRect();
  const down = key === 'ArrowDown';
  const rows = all.filter((t) => (down ? t.getBoundingClientRect().top > here.top + 1 : t.getBoundingClientRect().top < here.top - 1));
  if (rows.length === 0) return null;
  const nearest = (down ? Math.min : Math.max)(...rows.map((t) => t.getBoundingClientRect().top));
  const row = rows.filter((t) => Math.abs(t.getBoundingClientRect().top - nearest) < 2);
  return row.reduce((a, b) => (Math.abs(a.getBoundingClientRect().left - here.left) <= Math.abs(b.getBoundingClientRect().left - here.left) ? a : b));
}
