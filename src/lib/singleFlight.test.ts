import { describe, expect, it } from 'vitest';
import { createSingleFlight } from './singleFlight';

function deferred() {
  let resolve!: () => void;
  let reject!: (err: Error) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('createSingleFlight', () => {
  it('skips a tick while the previous task still runs', async () => {
    const guard = createSingleFlight();
    const first = deferred();
    let calls = 0;

    const running = guard.run(() => {
      calls += 1;
      return first.promise;
    });
    expect(guard.busy).toBe(true);
    await expect(
      guard.run(async () => {
        calls += 1;
      })
    ).resolves.toBe(false);
    expect(calls).toBe(1);

    first.resolve();
    await expect(running).resolves.toBe(true);
    expect(guard.busy).toBe(false);
    await expect(
      guard.run(async () => {
        calls += 1;
      })
    ).resolves.toBe(true);
    expect(calls).toBe(2);
  });

  it('releases the guard when a task fails', async () => {
    const guard = createSingleFlight();
    const failing = deferred();
    const running = guard.run(() => failing.promise);
    failing.reject(new Error('capture failed'));
    await expect(running).rejects.toThrow('capture failed');
    expect(guard.busy).toBe(false);
    await expect(guard.run(async () => {})).resolves.toBe(true);
  });
});
