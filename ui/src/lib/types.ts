export type Quality = 'GOOD' | 'UNCERTAIN' | 'BAD';

export interface TagState {
  value: number | boolean | null;
  quality: Quality;
  ts: number;
  clock_suspect: boolean;
}

export interface AlarmInfo {
  name: string;
  priority: number;
  message: string;
}

export interface TagInfo {
  path: string;
  area: string;
  type: string;
  unit: string | null;
  description: string | null;
  range: [number, number] | null;
  origin: 'source' | 'derived';
  alarms: AlarmInfo[];
}

export type Lifecycle = 'NORMAL' | 'UNACK_ACTIVE' | 'ACK_ACTIVE' | 'UNACK_RTN';

export interface AlarmView {
  tag: string;
  alarm: string;
  priority: number;
  message: string;
  cause: string | null;
  consequence: string | null;
  operator_action: string | null;
  state: Lifecycle;
  active: boolean;
  unacknowledged: boolean;
  shelved_until: number | null;
  out_of_service: boolean;
  suppressed: boolean;
  annunciated: boolean;
}

export type HistoryItem =
  | { kind: 'value'; ts: number; value: number | null; quality: Quality; clock_suspect: boolean; carried: boolean }
  | { kind: 'gap'; from: number; to: number }
  | { kind: 'lapse'; ts: number };

export interface Point {
  ts: number;
  value: number | null;
}

export interface Diagnostic {
  code: string;
  severity: 'error' | 'warning';
  location: { file: string; path: string; line: number; col: number; end_line: number; end_col: number };
  message: string;
  hint: string;
  requirement?: string;
  docs: string;
}

export interface DevStatus {
  generation: number;
  config: string;
  status: 'ok' | 'invalid' | 'refused';
  diagnostics: Diagnostic[];
  message: string | null;
}

export type ServerMessage =
  | { type: 'hello'; protocol: number; now: number }
  | ({ type: 'dev' } & DevStatus)
  | {
      type: 'snapshot';
      now: number;
      tags: Record<string, TagState | null>;
      alarms?: AlarmView[];
      flood?: string[];
    }
  | { type: 'tag'; tag: string; state: TagState; coalesced: number }
  | { type: 'unknown'; tag: string; coalesced: number }
  | { type: 'alarm'; alarm: AlarmView; coalesced: number }
  | { type: 'flood'; area: string; in_flood: boolean; coalesced: number }
  | { type: 'error'; code: string; message: string; tags?: string[] };
