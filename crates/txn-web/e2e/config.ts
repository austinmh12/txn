// Where the test server listens and who signs in. Override with environment
// variables when a port is taken or the template user differs.

/** Port txn-server listens on during the tests (not 3000, so a dev server can keep running). */
export const PORT = Number(process.env.TXN_E2E_PORT ?? 3100);
/** The app as the browser sees it. */
export const BASE_URL = `http://127.0.0.1:${PORT}`;
/** The user in the template database. */
export const USERNAME = process.env.TXN_E2E_USERNAME ?? 'e2e';
/** That user's password (only ever a throwaway test database). */
export const PASSWORD = process.env.TXN_E2E_PASSWORD ?? 'e2e-password-123';
