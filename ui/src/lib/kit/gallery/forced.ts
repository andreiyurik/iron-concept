export type Forced = 'hover' | 'active' | 'focus';

export function forced(node: HTMLElement, state: Forced): void {
  for (const target of node.querySelectorAll('.k-btn, .k-field')) target.setAttribute('data-force', state);
}
