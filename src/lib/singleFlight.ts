export interface SingleFlight {
  readonly busy: boolean;
  /**
   * Runs `task` unless an earlier task is still running. Resolves to false when the call was
   * skipped. A task error is passed on after the guard is released.
   */
  run(task: () => Promise<unknown>): Promise<boolean>;
}

/**
 * Lets only one task run at a time. Auto-Watch uses it so that a slow capture and answer never
 * overlaps the next interval tick.
 */
export function createSingleFlight(): SingleFlight {
  let busy = false;
  return {
    get busy() {
      return busy;
    },
    async run(task) {
      if (busy) return false;
      busy = true;
      try {
        await task();
      } finally {
        busy = false;
      }
      return true;
    },
  };
}
