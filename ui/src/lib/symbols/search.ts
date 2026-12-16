import { CATEGORIES, SYMBOLS, type Category, type SymbolSpec } from './manifest';

export interface Group {
  category: Category;
  label: string;
  specs: SymbolSpec[];
}

function words(query: string): string[] {
  return query.toLowerCase().split(/\s+/).filter(Boolean);
}

function haystack(spec: SymbolSpec): string {
  return [spec.name, spec.id, ...spec.keywords, ...spec.slots.map((s) => s.label)].join(' ').toLowerCase();
}

export function findSymbols(query: string, specs: readonly SymbolSpec[] = SYMBOLS): SymbolSpec[] {
  const wanted = words(query);
  return specs.filter((spec) => {
    const text = haystack(spec);
    return wanted.every((w) => text.includes(w));
  });
}

export function grouped(specs: readonly SymbolSpec[]): Group[] {
  return (Object.keys(CATEGORIES) as Category[])
    .map((category) => ({ category, label: CATEGORIES[category], specs: specs.filter((s) => s.category === category) }))
    .filter((g) => g.specs.length > 0);
}

export function slotWords(spec: SymbolSpec): string {
  const slots = spec.slots.map((s) => s.label.toLowerCase());
  return slots.length === 0 ? 'No bindable parts' : `binds: ${slots.join(', ')}`;
}
