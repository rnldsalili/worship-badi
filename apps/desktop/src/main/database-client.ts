import { failure } from "@worship-badi/contracts";
import type {
  DatabaseReply,
  DatabaseCommand,
  DatabaseOutputs,
  DatabaseValue,
  Result,
} from "@worship-badi/contracts";
import { utilityProcess } from "electron";
import type { UtilityProcess } from "electron";

export class DatabaseClient {
  private process: UtilityProcess | undefined;
  private nextId = 0;
  private readonly pending = new Map<
    number,
    {
      resolve: (value: Result<DatabaseValue>) => void;
      timer: ReturnType<typeof setTimeout>;
    }
  >();

  constructor(
    private readonly entry: string,
    private readonly file: string,
    private readonly migrations: string
  ) {}

  private start(): UtilityProcess {
    if (this.process) {
      return this.process;
    }
    const child = utilityProcess.fork(
      this.entry,
      [this.file, this.migrations],
      {
        serviceName: "Worship Badi database",
      }
    );
    this.process = child;
    child.on("message", (reply: DatabaseReply) => {
      const pending = this.pending.get(reply.id);
      if (pending) {
        clearTimeout(pending.timer);
        this.pending.delete(reply.id);
        pending.resolve(reply.result);
      }
    });
    child.on("exit", () => {
      if (this.process === child) {
        this.process = undefined;
        this.rejectPending();
      }
    });
    return child;
  }

  private rejectPending(): void {
    for (const pending of this.pending.values()) {
      clearTimeout(pending.timer);
      pending.resolve(
        failure(
          "UNAVAILABLE",
          "The local library service stopped. Your changes are still here. Retry to reconnect."
        )
      );
    }
    this.pending.clear();
  }

  request<C extends DatabaseCommand>(
    command: C
  ): Promise<Result<DatabaseOutputs[C["method"]]>> {
    try {
      const child = this.start();
      this.nextId += 1;
      const id = this.nextId;
      return new Promise((resolve) => {
        const timer = setTimeout(() => {
          // End this connection before allowing a retry; a timed-out write cannot race a new service.
          this.stop();
        }, 15_000);
        this.pending.set(id, {
          resolve: (value) =>
            resolve(value as Result<DatabaseOutputs[C["method"]]>),
          timer,
        });
        child.postMessage({ ...command, id });
      });
    } catch {
      return Promise.resolve(
        failure(
          "UNAVAILABLE",
          "The local library service could not start. Retry to reconnect."
        )
      );
    }
  }

  stop(): void {
    this.process?.kill();
    this.process = undefined;
    this.rejectPending();
  }
}
