import type { IconName } from './icons';

export type Size = 'sm' | 'md' | 'lg';
export type Variant = 'primary' | 'secondary' | 'ghost';
export type NoticeKind = 'info' | 'success' | 'warning' | 'error';

export interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  icon?: IconName;
  disabled?: boolean;
  unavailable?: boolean;
  reason?: string;
  checked?: boolean;
}

export type MenuEntry = MenuItem | 'separator';

export interface Choice {
  id: string;
  label: string;
  disabled?: boolean;
}
