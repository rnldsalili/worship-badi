import { SongSaveInputSchema, songContentKey } from "@worship-badi/contracts";
import type { Result, SongsBridge } from "@worship-badi/contracts";
import { compileLyrics } from "@worship-badi/domain";
import type { Song } from "@worship-badi/domain";
import { Effect } from "effect";
import type { Fiber } from "effect";

import { WorkflowRuntime } from "../../../shared/workflows";

interface SongSaveState {
  draft: Song;
  status: "saved" | "saving" | "error";
  message: string;
  conflict: boolean;
}
export class SongSaveController {
  private state: SongSaveState;
  private committedKey: string;
  private generation = 0;
  private uncertain: Song | undefined;
  private active: Promise<boolean> | undefined;
  private readonly runtime = new WorkflowRuntime();
  private timer: Fiber.Fiber<void> | undefined;
  private readonly listeners = new Set<() => void>();

  constructor(
    initial: Song,
    private readonly bridge: SongsBridge,
    private readonly committed: (song: Song) => void
  ) {
    this.state = {
      draft: structuredClone(initial),
      status: initial.revision ? "saved" : "saving",
      message: "",
      conflict: false,
    };
    this.committedKey = initial.revision ? songContentKey(initial) : "";
  }
  getSnapshot = (): SongSaveState => this.state;
  subscribe = (callback: () => void): (() => void) => {
    this.listeners.add(callback);
    return () => this.listeners.delete(callback);
  };
  private emit(state: SongSaveState): void {
    this.state = state;
    for (const listener of this.listeners) {
      listener();
    }
  }
  edit(draft: Song): void {
    this.generation += 1;
    this.runtime.cancel(this.timer);
    this.emit({
      ...this.state,
      draft: { ...draft, revision: this.state.draft.revision },
      status: "saving",
      message: "",
    });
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
    this.active ??= this.runtime.run(this.drain()).finally(() => {
      this.active = undefined;
    });
    return this.active;
  }
  saveCopy(): void {
    if (this.active) {
      return;
    }
    this.committedKey = "";
    this.uncertain = undefined;
    this.emit({
      ...this.state,
      draft: { ...this.state.draft, id: crypto.randomUUID(), revision: 0 },
      conflict: false,
      status: "saving",
      message: "",
    });
    void this.flush();
  }
  private save(draft: Song): Effect.Effect<Result<Song>> {
    return Effect.gen({ self: this }, function* workflow() {
      const result = yield* Effect.tryPromise(() =>
        this.bridge.save({ song: draft, expectedRevision: draft.revision })
      );
      if (!result.ok && result.error.code === "STALE_REVISION") {
        const current = yield* Effect.tryPromise(() =>
          this.bridge.get({ id: draft.id })
        );
        if (
          current.ok &&
          (songContentKey(current.value) === songContentKey(draft) ||
            (this.uncertain &&
              songContentKey(current.value) === songContentKey(this.uncertain)))
        ) {
          return current;
        }
      }
      if (!result.ok && result.error.code !== "STALE_REVISION") {
        this.uncertain = draft;
      }
      return result;
    }).pipe(
      Effect.catchCause(() => {
        this.uncertain = draft;
        return Effect.succeed<Result<Song>>({
          ok: false,
          error: {
            code: "UNAVAILABLE",
            message:
              "Your song could not be saved. Your draft is still here. Retry to reconnect.",
          },
        });
      })
    );
  }
  private drain(): Effect.Effect<boolean> {
    return Effect.gen({ self: this }, function* workflow() {
      for (;;) {
        const { generation } = this;
        let candidate: Song;
        try {
          const sections = compileLyrics(
            this.state.draft.lyricsSource,
            this.state.draft.linesPerSlide,
            this.state.draft.sections
          );
          candidate = { ...this.state.draft, sections };
        } catch (error) {
          this.emit({
            ...this.state,
            status: "error",
            message:
              error instanceof Error
                ? error.message
                : "Check the lyric syntax.",
          });
          return false;
        }
        const validation = SongSaveInputSchema.safeParse({
          song: candidate,
          expectedRevision: candidate.revision,
        });
        if (!validation.success) {
          this.emit({
            ...this.state,
            status: "error",
            message: validation.error.issues
              .map((issue) => issue.message)
              .join(" "),
          });
          return false;
        }
        const parsed = validation.data;
        if (
          !this.uncertain &&
          songContentKey(parsed.song) === this.committedKey
        ) {
          this.emit({
            ...this.state,
            draft: parsed.song,
            status: "saved",
            message: "",
            conflict: false,
          });
          return true;
        }
        this.emit({ ...this.state, status: "saving", message: "" });
        // Each write needs the revision returned by the previous committed write.
        // oxlint-disable-next-line no-await-in-loop
        const result = yield* this.save(parsed.song);
        if (!result.ok) {
          this.committedKey = "";
          this.emit({
            ...this.state,
            status: "error",
            message: result.error.message,
            conflict: result.error.code === "STALE_REVISION",
          });
          return false;
        }
        this.uncertain = undefined;
        this.committedKey = songContentKey(result.value);
        this.committed(result.value);
        const draft = { ...this.state.draft, revision: result.value.revision };
        if (
          generation === this.generation &&
          songContentKey(draft) === this.committedKey
        ) {
          this.emit({
            draft: result.value,
            status: "saved",
            message: "",
            conflict: false,
          });
          return true;
        }
        this.emit({ ...this.state, draft });
      }
    });
  }

  dispose(): void {
    this.runtime.cancel(this.timer);
    this.listeners.clear();
    void this.runtime.dispose();
  }
}
