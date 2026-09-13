import { parseSongSave, songContentKey } from "@worship-badi/contracts";
import type { Result, SongsBridge } from "@worship-badi/contracts";
import type { Song } from "@worship-badi/domain";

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
  private timer: ReturnType<typeof setTimeout> | undefined;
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
    clearTimeout(this.timer);
    this.emit({
      ...this.state,
      draft: { ...draft, revision: this.state.draft.revision },
      status: "saving",
      message: "",
    });
    this.timer = setTimeout(() => {
      void this.flush();
    }, 300);
  }
  flush(): Promise<boolean> {
    clearTimeout(this.timer);
    this.active ??= this.drain().finally(() => {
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
  private async save(draft: Song): Promise<Result<Song>> {
    try {
      const result = await this.bridge.save({
        song: draft,
        expectedRevision: draft.revision,
      });
      if (!result.ok && result.error.code === "STALE_REVISION") {
        const current = await this.bridge.get({ id: draft.id });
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
    } catch {
      this.uncertain = draft;
      return {
        ok: false,
        error: {
          code: "UNAVAILABLE",
          message:
            "Your song could not be saved. Your draft is still here. Retry to reconnect.",
        },
      };
    }
  }
  private async drain(): Promise<boolean> {
    for (;;) {
      const { generation } = this;
      const parsed = parseSongSave({
        song: this.state.draft,
        expectedRevision: this.state.draft.revision,
      });
      if (!parsed) {
        this.emit({
          ...this.state,
          status: "error",
          message:
            "Enter a title and section names. Keep at least one slide per section and stay within the song size limits.",
        });
        return false;
      }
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
      const result = await this.save(parsed.song);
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
  }
  dispose(): void {
    clearTimeout(this.timer);
    this.listeners.clear();
  }
}
