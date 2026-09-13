import {
  DatabaseReplySchema,
  DatabaseRequestSchema,
  ResponseSchemas,
  failure,
} from "@worship-badi/contracts";
import type {
  DatabaseCommand,
  DatabaseOutputs,
  DatabaseValue,
  Result,
} from "@worship-badi/contracts";
import { Deferred, Effect, Scope } from "effect";
import { utilityProcess } from "electron";

import { WorkflowRuntime } from "../shared/workflows";

export interface WorkerPort {
  send: (message: unknown) => void;
  kill: () => void;
  onMessage: (callback: (message: unknown) => void) => () => void;
  onExit: (callback: () => void) => () => void;
}
interface Connection {
  port: WorkerPort;
  ended: Deferred.Deferred<void>;
  closing: boolean;
  exited: boolean;
  pending: Map<number, (result: Result<DatabaseValue>) => void>;
}
export class DatabaseClient {
  private readonly runtime = new WorkflowRuntime();
  private connection: Connection | undefined;
  private nextId = 0;
  constructor(
    private readonly entry: string,
    private readonly file: string,
    private readonly migrations: string,
    private readonly factory?: () => WorkerPort,
    private readonly timeoutMs = 15_000
  ) {}
  private createPort(): WorkerPort {
    if (this.factory) {
      return this.factory();
    }
    const child = utilityProcess.fork(
      this.entry,
      [this.file, this.migrations],
      { serviceName: "Worship Badi database" }
    );
    return {
      send: (message) => child.postMessage(message),
      kill: () => {
        child.kill();
      },
      onMessage: (callback) => {
        child.on("message", callback);
        return () => {
          child.removeListener("message", callback);
        };
      },
      onExit: (callback) => {
        child.on("exit", callback);
        return () => {
          child.removeListener("exit", callback);
        };
      },
    };
  }
  private static end(
    connection: Connection,
    graceful = false
  ): Effect.Effect<void> {
    return Effect.gen(function* endConnection() {
      if (connection.exited) {
        return;
      }
      if (!connection.closing) {
        connection.closing = true;
        if (graceful) {
          try {
            connection.port.send({ type: "shutdown" });
          } catch {
            connection.port.kill();
          }
        } else {
          connection.port.kill();
        }
      }
      yield* Deferred.await(connection.ended).pipe(
        Effect.timeout(1000),
        Effect.catchTag("TimeoutError", () =>
          Effect.gen(function* forceStop() {
            connection.port.kill();
            yield* Deferred.await(connection.ended);
          })
        )
      );
    });
  }
  private connect(): Effect.Effect<Connection> {
    return Effect.gen({ self: this }, function* workflow() {
      if (this.connection?.closing) {
        yield* Deferred.await(this.connection.ended);
      }
      if (this.connection && !this.connection.exited) {
        return this.connection;
      }
      const connection = yield* Effect.acquireRelease(
        Effect.sync(() => {
          const value: Connection = {
            port: this.createPort(),
            ended: Deferred.makeUnsafe(),
            closing: false,
            exited: false,
            pending: new Map(),
          };
          const removeMessage = value.port.onMessage((message) => {
            const reply = DatabaseReplySchema.safeParse(message);
            if (reply.success) {
              value.pending.get(reply.data.id)?.(reply.data.result);
            } else {
              value.closing = true;
              value.port.kill();
            }
          });
          const removeExit = value.port.onExit(() => {
            value.exited = true;
            removeMessage();
            removeExit();
            for (const resume of value.pending.values()) {
              resume(
                failure(
                  "UNAVAILABLE",
                  "The local library service stopped. Retry to reconnect."
                )
              );
            }
            value.pending.clear();
            // Explicit undefined selects the two-argument overload.
            // oxlint-disable-next-line unicorn/no-useless-undefined
            Effect.runSync(Deferred.succeed(value.ended, undefined));
          });
          return value;
        }),
        (value) => DatabaseClient.end(value, true)
      ).pipe(Scope.provide(this.runtime.managed.scope));
      this.connection = connection;
      return connection;
    });
  }
  request<C extends DatabaseCommand>(
    command: C
  ): Promise<Result<DatabaseOutputs[C["method"]]>> {
    const task = Effect.gen({ self: this }, function* task() {
      const connection = yield* this.connect();
      this.nextId += 1;
      const id = this.nextId;
      const result = yield* Effect.callback<Result<DatabaseValue>>((resume) => {
        connection.pending.set(id, (value) => resume(Effect.succeed(value)));
        try {
          connection.port.send(DatabaseRequestSchema.parse({ ...command, id }));
        } catch {
          resume(
            Effect.succeed(
              failure("UNAVAILABLE", "The database request could not be sent.")
            )
          );
        }
        return Effect.sync(() => {
          connection.pending.delete(id);
        });
      }).pipe(
        Effect.timeout(this.timeoutMs),
        Effect.catchTag("TimeoutError", () =>
          Effect.gen({ self: this }, function* timeoutResult() {
            yield* DatabaseClient.end(connection);
            return failure(
              "UNAVAILABLE",
              "The local library service timed out. Your draft is still here. Retry to reconnect."
            );
          })
        )
      );
      const parsed = ResponseSchemas[command.method].safeParse(result);
      return (
        parsed.success
          ? parsed.data
          : failure("UNAVAILABLE", "The library returned an invalid response.")
      ) as Result<DatabaseOutputs[C["method"]]>;
    }).pipe(
      Effect.catchCause(() =>
        Effect.succeed(
          failure("UNAVAILABLE", "The local library service could not start.")
        )
      )
    );
    return this.runtime.run(task);
  }
  stop(): Promise<void> {
    return this.runtime.dispose();
  }
}
