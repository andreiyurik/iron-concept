import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

export const binary = resolve(process.env.IRON_BIN ?? '../target/debug/iron');

export interface DevSite {
  base: string;
  project: string;
  read: (file: string) => string;
  write: (file: string, text: string) => void;
  running: () => boolean;
  signal: (name: NodeJS.Signals) => void;
  restart: (args: string[]) => Promise<DevSite>;
  stop: () => Promise<void>;
}

async function healthy(base: string, child: ChildProcess, log: () => string): Promise<void> {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) throw new Error(`iron dev exited with ${child.exitCode}:\n${log()}`);
    try {
      if ((await fetch(`${base}/api/v1/health`)).ok) return;
    } catch {
      await new Promise((r) => setTimeout(r, 50));
    }
  }
  throw new Error(`iron dev did not answer within 60 s:\n${log()}`);
}

const PORT_ATTEMPTS = 5;

export async function runDev(project: string, args: string[] = [], attempt = 1, samePort?: number): Promise<DevSite> {
  const port = samePort ?? 28000 + Math.floor(Math.random() * 1000);
  const base = `http://127.0.0.1:${port}`;
  const child = spawn(binary, ['dev', '--project', project, '--port', String(port), ...args], { stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  child.stdout?.on('data', (chunk) => (output += String(chunk)));
  child.stderr?.on('data', (chunk) => (output += String(chunk)));
  const running = () => child.exitCode === null && child.signalCode === null;
  const end = async (signal: NodeJS.Signals) => {
    child.kill(signal);
    await new Promise((r) => (running() ? child.once('exit', r) : r(null)));
  };
  const stop = () => end('SIGINT');
  try {
    await healthy(base, child, () => output);
  } catch (e) {
    await stop();
    if (attempt < PORT_ATTEMPTS && output.includes('Address already in use')) return runDev(project, args, attempt + 1);
    throw e;
  }
  return {
    base,
    project,
    read: (file) => readFileSync(join(project, file), 'utf8'),
    write: (file, text) => writeFileSync(join(project, file), text),
    running,
    signal: (name) => void child.kill(name),
    restart: async (next) => {
      await end('SIGKILL');
      return runDev(project, next, PORT_ATTEMPTS, port);
    },
    stop,
  };
}

export function copyExample(name: string): string {
  const project = join(mkdtempSync(join(tmpdir(), `iron-${name}-`)), name);
  cpSync(resolve('../examples', name), project, { recursive: true });
  return project;
}

export function newProject(template: string): string {
  const project = join(mkdtempSync(join(tmpdir(), `iron-new-${template}-`)), 'site');
  execFileSync(binary, ['new', project, '--template', template], { stdio: 'ignore' });
  return project;
}
