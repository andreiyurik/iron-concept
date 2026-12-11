import type { Page } from '@playwright/test';
import type { AlarmView, ServerMessage } from '../src/lib/types';

export function alarmOf(tag: string, alarm: string, priority: number, unacknowledged: boolean): AlarmView {
  return {
    tag,
    alarm,
    priority,
    message: `Injected priority ${priority}`,
    cause: null,
    consequence: null,
    operator_action: null,
    state: unacknowledged ? 'UNACK_ACTIVE' : 'ACK_ACTIVE',
    active: true,
    unacknowledged,
    shelved_until: null,
    out_of_service: false,
    suppressed: false,
    annunciated: true,
    since: Date.now(),
  };
}

export async function injectMessages(page: Page, rewrite: (message: ServerMessage) => ServerMessage | null): Promise<void> {
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const changed = rewrite(JSON.parse(String(data)) as ServerMessage);
      if (changed) ws.send(JSON.stringify(changed));
    });
  });
}
