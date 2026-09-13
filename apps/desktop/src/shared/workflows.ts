import { Effect, Fiber, Layer, ManagedRuntime } from "effect";

/** An explicit lifetime for process services or a mounted editor's workflows. */
export class WorkflowRuntime {
  readonly managed = ManagedRuntime.make(Layer.empty);
  fork<A, E>(task: Effect.Effect<A, E>): Fiber.Fiber<A, E> {
    return this.managed.runSync(
      Effect.forkIn(task, this.managed.scope, { startImmediately: true })
    );
  }
  run<A, E>(task: Effect.Effect<A, E>, signal?: AbortSignal): Promise<A> {
    const fiber = this.fork(task);
    return this.managed.runPromise(
      Fiber.join(fiber).pipe(Effect.ensuring(Fiber.interrupt(fiber))),
      signal ? { signal } : undefined
    );
  }
  cancel(fiber: Fiber.Fiber<unknown, unknown> | undefined): void {
    if (fiber) {
      this.managed.runFork(Fiber.interrupt(fiber));
    }
  }
  dispose(): Promise<void> {
    return this.managed.dispose();
  }
}
