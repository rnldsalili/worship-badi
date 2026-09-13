import { parseLibraryName } from "@worship-badi/contracts";
import type { Result } from "@worship-badi/contracts";
import type { LibrarySettings } from "@worship-badi/domain";
import { Effect } from "effect";
import type { Fiber } from "effect";

import { WorkflowRuntime } from "../shared/workflows";

interface SaveState {
  draft: string;
  status: "saved" | "saving" | "error";
  message: string;
}

export class SaveController {
  private state: SaveState;
  private committed: string | undefined;
  private revision = 0;
  private readonly runtime = new WorkflowRuntime();
  private timer: Fiber.Fiber<void> | undefined;
  private active: Promise<boolean> | undefined;
  private readonly listeners = new Set<() => void>();

  constructor(
    initial: LibrarySettings,
    private readonly save: (input: {
      name: string;
    }) => Promise<Result<LibrarySettings>>
  ) {
    this.committed = initial.name;
    this.state = { draft: initial.name, message: "", status: "saved" };
  }

  getSnapshot = (): SaveState => this.state;
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private emit(state: SaveState): void {
    this.state = state;
    for (const listener of this.listeners) {
      listener();
    }
  }

  edit(draft: string): void {
    this.revision += 1;
    this.runtime.cancel(this.timer);
    this.emit({ draft, message: "", status: "saving" });
    this.timer = this.runtime.fork(
      Effect.sleep(300).pipe(
        Effect.tap(() =>
          Effect.sync(() => {
            void this.flush();
          })
        )
      )
    );
  }

  flush(): Promise<boolean> {
    this.runtime.cancel(this.timer);
    if (this.active) {
      return this.active;
    }
    this.active = this.runtime.run(this.drain()).finally(() => {
      this.active = undefined;
    });
    return this.active;
  }

  private drain(): Effect.Effect<boolean> {
    return Effect.gen({ self: this }, function* workflow() {
      for (;;) {
        const { revision } = this;
        const name = parseLibraryName({ name: this.state.draft });
        if (name === null) {
          this.emit({
            ...this.state,
            message: "Enter a library name to save your changes.",
            status: "error",
          });
          return false;
        }
        if (name === this.committed) {
          this.emit({ draft: name, message: "", status: "saved" });
          return true;
        }
        this.emit({ ...this.state, message: "", status: "saving" });
        const result = yield* Effect.tryPromise(() => this.save({ name })).pipe(
          Effect.catchCause(() =>
            Effect.succeed<Result<LibrarySettings>>({
              ok: false,
              error: {
                code: "UNAVAILABLE",
                message: "Your changes could not be saved. Try again.",
              },
            })
          )
        );
        if (!result.ok) {
          // A missing acknowledgement does not prove the transaction failed.
          this.committed = undefined;
          this.emit({
            ...this.state,
            message: result.error.message,
            status: "error",
          });
          return false;
        }
        this.committed = result.value.name;
        if (revision === this.revision) {
          this.emit({ draft: this.committed, message: "", status: "saved" });
          return true;
        }
      }
    });
  }

  dispose(): void {
    this.runtime.cancel(this.timer);
    this.listeners.clear();
    void this.runtime.dispose();
  }
}
