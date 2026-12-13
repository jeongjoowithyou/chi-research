// A 20-line test runner that works unchanged under `node` and `bun`.
type T = { name: string; fn: () => unknown };
const tests: T[] = [];
export const test = (name: string, fn: () => unknown) => tests.push({ name, fn });
export function eq(got: unknown, want: unknown, msg = "") {
  const g = JSON.stringify(got), w = JSON.stringify(want);
  if (g !== w) throw new Error(`${msg} got ${g}, want ${w}`);
}
export function throws(fn: () => unknown, needle: string) {
  try { fn(); } catch (e) { if (String(e).includes(needle)) return; throw new Error(`wrong error: ${e}`); }
  throw new Error(`expected throw containing "${needle}"`);
}
export async function run() {
  let failed = 0;
  for (const t of tests) {
    try { await t.fn(); console.log(`ok   ${t.name}`); }
    catch (e) { failed++; console.log(`FAIL ${t.name}\n     ${(e as Error).message}`); }
  }
  const rt = typeof (globalThis as any).Bun !== "undefined" ? `bun ${(globalThis as any).Bun.version}` : `node ${process.version}`;
  console.log(`${tests.length - failed}/${tests.length} passed on ${rt}`);
  if (failed) process.exit(1);
}
