import { SYMBOLS, type SymbolSpec } from './manifest';

const files = import.meta.glob<string>('./*/*.svg', { query: '?raw', import: 'default', eager: true });

export function sourceOf(spec: SymbolSpec): string {
  const source = files[`./${spec.category}/${spec.id}.svg`];
  if (source === undefined) throw new Error(`the symbol ${spec.id} has no file ${spec.category}/${spec.id}.svg`);
  return source;
}

export const LIBRARY: readonly { spec: SymbolSpec; source: string }[] = SYMBOLS.map((spec) => ({ spec, source: sourceOf(spec) }));
