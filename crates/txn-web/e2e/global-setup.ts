// Starts everything the browser tests need, and returns the teardown:
//
// 1. builds txn-server, txn-admin and the web app (skip with TXN_E2E_SKIP_BUILD=1);
// 2. makes sure the template database `txn_e2e_template` exists, with the
//    test user in it (created automatically where `script` can give
//    `txn-admin add-user` a terminal; on Windows it is a one-time manual step,
//    see README.md);
// 3. copies the template into a throwaway `txn_e2e_<time>` database and runs
//    `txn-admin migrate` on it, so new migrations apply without a new template;
// 4. starts txn-server on it (serving the built web app) and seeds a few
//    transactions through the API;
// 5. teardown stops the server and drops the throwaway database.
//
// Everything runs on the test Postgres server, never on a `transactions` database.

import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { createWriteStream, existsSync } from 'node:fs';
import path from 'node:path';
import { Client } from 'pg';
import { BASE_URL, PASSWORD, PORT, USERNAME } from './config';
import { seed } from './seed';

const ROOT = path.resolve(__dirname, '..', '..', '..');
const WEB = path.join(ROOT, 'crates', 'txn-web');
const POSTGRES = (process.env.TXN_E2E_POSTGRES ?? 'postgres://postgres:postgres@localhost:5432').replace(/\/+$/, '');
const TEMPLATE = 'txn_e2e_template';
const WINDOWS = process.platform === 'win32';
const EXE = WINDOWS ? '.exe' : '';
const BIN = path.join(process.env.CARGO_TARGET_DIR ?? path.join(ROOT, 'target'), 'debug');
const ADMIN = path.join(BIN, `txn-admin${EXE}`);
const SERVER = path.join(BIN, `txn-server${EXE}`);

function run(command: string, args: string[], options: { cwd?: string; input?: string } = {}): string {
  const result = spawnSync(command, args, {
    cwd: options.cwd ?? ROOT,
    input: options.input,
    encoding: 'utf8',
    stdio: [options.input === undefined ? 'inherit' : 'pipe', 'pipe', 'inherit'],
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(' ')} failed (exit ${result.status}):\n${result.stdout}`);
  }
  return result.stdout;
}

function databaseUrl(name: string): string {
  if (name === 'transactions') throw new Error('refusing to use the real `transactions` database');
  return `${POSTGRES}/${name}`;
}

async function withPostgres<T>(work: (client: Client) => Promise<T>): Promise<T> {
  const client = new Client({ connectionString: databaseUrl('postgres') });
  await client.connect();
  try {
    return await work(client);
  } finally {
    await client.end();
  }
}

function build(): void {
  if (process.env.TXN_E2E_SKIP_BUILD === '1') return;
  run('cargo', ['build', '-p', 'txn-server', '-p', 'txn-admin']);
  run('trunk', ['build'], { cwd: WEB });
}

/// `txn-admin add-user` reads the password from a terminal, so run it under
/// `script`, which gives it one and passes our stdin through.
function addTemplateUser(): void {
  const command = [ADMIN, '--database-url', databaseUrl(TEMPLATE), 'add-user', USERNAME];
  const input = `${PASSWORD}\n${PASSWORD}\n`;
  if (process.platform === 'darwin') {
    run('script', ['-q', '/dev/null', ...command], { input });
  } else {
    const quoted = command.map((part) => `'${part.replace(/'/g, `'\\''`)}'`).join(' ');
    run('script', ['-qec', quoted, '/dev/null'], { input });
  }
}

async function ensureTemplate(): Promise<void> {
  const exists = await withPostgres(async (client) => {
    const found = await client.query('SELECT 1 FROM pg_database WHERE datname = $1', [TEMPLATE]);
    return found.rowCount === 1;
  });
  if (exists) return;
  if (WINDOWS) {
    throw new Error(
      `The template database ${TEMPLATE} is missing. Create it once (see crates/txn-web/e2e/README.md):\n` +
        `  target\\debug\\txn-admin.exe --database-url ${databaseUrl(TEMPLATE)} migrate\n` +
        `  target\\debug\\txn-admin.exe --database-url ${databaseUrl(TEMPLATE)} add-user ${USERNAME}\n` +
        `and type the password ${PASSWORD} twice.`,
    );
  }
  run(ADMIN, ['--database-url', databaseUrl(TEMPLATE), 'migrate']);
  try {
    addTemplateUser();
  } catch (error) {
    // Don't leave a template without its user behind.
    await withPostgres((client) => client.query(`DROP DATABASE IF EXISTS "${TEMPLATE}"`));
    throw error;
  }
}

async function waitForServer(server: ChildProcess): Promise<void> {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    if (server.exitCode !== null) throw new Error(`txn-server exited with ${server.exitCode}; see e2e/server.log`);
    try {
      const response = await fetch(`${BASE_URL}/api/version`);
      if (response.status === 401) return;
    } catch {
      // Not listening yet.
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error('txn-server did not start within 30 s; see e2e/server.log');
}

export default async function globalSetup(): Promise<() => Promise<void>> {
  if (!existsSync(SERVER) && process.env.TXN_E2E_SKIP_BUILD === '1') {
    throw new Error(`${SERVER} is missing: build it first or unset TXN_E2E_SKIP_BUILD`);
  }
  const taken = await fetch(`${BASE_URL}/api/version`).then(
    () => true,
    () => false,
  );
  if (taken) throw new Error(`Something already listens on ${BASE_URL}; stop it or set TXN_E2E_PORT`);
  build();
  await ensureTemplate();

  const database = `txn_e2e_${Date.now()}`;
  await withPostgres((client) => client.query(`CREATE DATABASE "${database}" TEMPLATE "${TEMPLATE}"`));
  const drop = () =>
    withPostgres((client) => client.query(`DROP DATABASE IF EXISTS "${database}" WITH (FORCE)`));

  let server: ChildProcess | undefined;
  try {
    run(ADMIN, ['--database-url', databaseUrl(database), 'migrate']);
    const log = createWriteStream(path.join(__dirname, 'server.log'));
    server = spawn(SERVER, [], {
      cwd: ROOT,
      env: {
        ...process.env,
        DATABASE_URL: databaseUrl(database),
        TXN_SERVER_ADDR: `127.0.0.1:${PORT}`,
        TXN_WEB_DIST: path.join(WEB, 'dist'),
      },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    server.stdout?.pipe(log);
    server.stderr?.pipe(log);
    await waitForServer(server);
    await seed(BASE_URL);
  } catch (error) {
    server?.kill();
    await drop();
    throw error;
  }

  return async () => {
    if (server && server.exitCode === null) {
      const exited = new Promise((resolve) => server?.once('exit', resolve));
      server.kill();
      await exited;
    }
    await drop();
  };
}
