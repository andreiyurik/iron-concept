export interface Route {
  screen: string;
  param: string;
}

function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return '';
  }
}

function parse(hash: string): Route {
  const [head, ...rest] = hash.replace(/^#\/?/, '').split('/');
  const screen = head === 'mimic' ? 'mimics' : head;
  return { screen: screen || 'overview', param: decoded(rest.join('/')) };
}

export function href(screen: string, param = ''): string {
  return param ? `#/${screen}/${encodeURIComponent(param)}` : `#/${screen}`;
}

class Router {
  current = $state(parse(location.hash));

  constructor() {
    addEventListener('hashchange', () => (this.current = parse(location.hash)));
  }

  go(screen: string, param = ''): void {
    location.hash = href(screen, param);
  }
}

export const router = new Router();
