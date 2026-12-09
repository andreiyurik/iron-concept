import { getInBackground, SESSION_ENDED, sessionEnded } from './session';
import type { AlarmView, DevStatus, HistoryItem, Point, ServerMessage, TagInfo, TagState } from './types';

export const WINDOW_MS = 10 * 60 * 1000;
const PROTOCOL = 1;
const SERVICE_RESTART = 1012;
const FIRST_RETRY_MS = 1000;
const RESTART_RETRY_MS = 100;

export type Connection = 'connecting' | 'live' | 'reconnecting' | 'incompatible';

export function alarmKey(a: { tag: string; alarm: string }): string {
  return `${a.tag}/${a.alarm}`;
}

function toPoints(items: HistoryItem[]): Point[] {
  const points: Point[] = [];
  for (const item of items) {
    if (item.kind === 'value') {
      points.push({ ts: item.ts, value: item.quality === 'BAD' ? null : item.value });
    } else if (item.kind === 'gap') {
      points.push({ ts: item.from, value: null });
    } else {
      points.push({ ts: item.ts, value: null });
    }
  }
  return points;
}

function numeric(state: TagState | null): number | null {
  if (!state || state.quality === 'BAD' || state.value === null) return null;
  return typeof state.value === 'boolean' ? (state.value ? 1 : 0) : state.value;
}

export class Live {
  site = $state('');
  tags = $state<TagInfo[]>([]);
  states = $state<Record<string, TagState | null>>({});
  series = $state<Record<string, Point[]>>({});
  alarms = $state<Record<string, AlarmView>>({});
  flood = $state<string[]>([]);
  connection = $state<Connection>('connecting');
  problem = $state('');
  now = $state(Date.now());
  dev = $state<DevStatus | null>(null);

  private socket: WebSocket | null = null;
  private retry = FIRST_RETRY_MS;

  async start(): Promise<void> {
    setInterval(() => (this.now = Date.now()), 1000);
    await this.loadTags((path) => fetch(path));
    this.connect();
  }

  private async loadTags(get: (path: string) => Promise<Response>): Promise<void> {
    for (;;) {
      try {
        const answer = await get('/api/v1/tags');
        if (answer.status === 401) {
          sessionEnded();
          return;
        }
        if (!answer.ok) throw new Error(`tags: HTTP ${answer.status}`);
        const body = (await answer.json()) as { site: string; tags: TagInfo[] };
        this.site = body.site;
        this.tags = body.tags;
        this.problem = '';
        return;
      } catch (e) {
        this.problem = `Cannot reach the server (${String(e)}); retrying.`;
        await new Promise((r) => setTimeout(r, 2000));
      }
    }
  }

  private connect(): void {
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
    const socket = new WebSocket(`${scheme}://${location.host}/api/v1/ws`);
    this.socket = socket;
    socket.onmessage = (event) => this.receive(JSON.parse(String(event.data)) as ServerMessage);
    socket.onclose = (event) => {
      if (this.socket !== socket || this.connection === 'incompatible') return;
      if (event.code === SESSION_ENDED) {
        sessionEnded();
        return;
      }
      this.connection = 'reconnecting';
      const wait = event.code === SERVICE_RESTART ? RESTART_RETRY_MS : this.retry;
      setTimeout(() => void this.reconnect(), wait);
      if (event.code !== SERVICE_RESTART) this.retry = Math.min(this.retry * 2, 10000);
    };
  }

  private async reconnect(): Promise<void> {
    await this.loadTags(getInBackground);
    this.connect();
  }

  private receive(message: ServerMessage): void {
    switch (message.type) {
      case 'dev': {
        const { type: _, ...status } = message;
        this.dev = status;
        return;
      }
      case 'hello':
        if (message.protocol !== PROTOCOL) {
          this.connection = 'incompatible';
          this.problem = `The server speaks WebSocket protocol ${message.protocol}; this page speaks ${PROTOCOL}. Reload the page.`;
          this.socket?.close();
          return;
        }
        this.socket?.send(JSON.stringify({ type: 'subscribe', tags: this.tags.map((t) => t.path), alarms: true }));
        return;
      case 'snapshot':
        this.states = message.tags;
        this.alarms = Object.fromEntries((message.alarms ?? []).map((a) => [alarmKey(a), a]));
        this.flood = message.flood ?? [];
        this.connection = 'live';
        this.retry = FIRST_RETRY_MS;
        void this.loadHistory(message.now);
        return;
      case 'tag':
        this.states[message.tag] = message.state;
        this.append(message.tag, { ts: message.state.ts, value: numeric(message.state) });
        return;
      case 'unknown':
        this.states[message.tag] = null;
        this.append(message.tag, { ts: Date.now(), value: null });
        return;
      case 'alarm':
        this.alarms[alarmKey(message.alarm)] = message.alarm;
        return;
      case 'flood':
        this.flood = message.in_flood
          ? [...new Set([...this.flood, message.area])]
          : this.flood.filter((a) => a !== message.area);
        return;
      case 'error':
        this.problem = `${message.code}: ${message.message}`;
        return;
    }
  }

  private append(tag: string, point: Point): void {
    const points = this.series[tag] ?? [];
    const last = points[points.length - 1];
    if (last && point.ts <= last.ts) return;
    const start = Date.now() - WINDOW_MS;
    const kept = points.filter((p, i) => p.ts >= start || points[i + 1]?.ts >= start);
    this.series[tag] = [...kept, point];
  }

  private async loadHistory(to: number): Promise<void> {
    const from = to - WINDOW_MS;
    await Promise.all(
      this.tags.map(async (tag) => {
        try {
          const answer = await getInBackground(`/api/v1/history?tag=${encodeURIComponent(tag.path)}&from=${from}&to=${to + 1}`);
          if (!answer.ok) return;
          const body = (await answer.json()) as { items: HistoryItem[] };
          const history = toPoints(body.items);
          const newest = history[history.length - 1]?.ts ?? 0;
          const live = (this.series[tag.path] ?? []).filter((p) => p.ts > newest);
          this.series[tag.path] = [...history, ...live];
        } catch {
          return;
        }
      }),
    );
  }

  async act(alarm: AlarmView, action: 'acknowledge'): Promise<void> {
    const path = `/api/v1/alarms/${encodeURIComponent(alarm.tag)}/${encodeURIComponent(alarm.alarm)}/${action}`;
    try {
      const answer = await fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
      const body = await answer.json();
      if (answer.ok) {
        this.alarms[alarmKey(body.alarm)] = body.alarm as AlarmView;
        this.problem = '';
      } else {
        this.problem = `Could not ${action} ${alarm.tag} ${alarm.alarm}: ${body.error?.message ?? answer.status}`;
      }
    } catch (e) {
      this.problem = `Could not ${action} ${alarm.tag} ${alarm.alarm}: ${String(e)}`;
    }
  }
}
