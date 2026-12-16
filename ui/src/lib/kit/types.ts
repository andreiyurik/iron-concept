export type Size = 'sm' | 'md' | 'lg';
export type Variant = 'primary' | 'secondary' | 'ghost';
export type NoticeKind = 'info' | 'success' | 'warning' | 'error';

export interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  disabled?: boolean;
  checked?: boolean;
}

export type MenuEntry = MenuItem | 'separator';

export interface Choice {
  id: string;
  label: string;
  disabled?: boolean;
}
