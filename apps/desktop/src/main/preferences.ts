import { randomUUID } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { AppearanceSchema, failure } from "@worship-badi/contracts";
import type { Result } from "@worship-badi/contracts";
import type { Theme } from "@worship-badi/domain";
import { Effect, Semaphore } from "effect";

export class PreferencesService {
  private readonly serial = Semaphore.makeUnsafe(1);
  constructor(private readonly profile: string) {}
  read(): Effect.Effect<Theme> {
    return Effect.tryPromise(async () => {
      const input: unknown = JSON.parse(
        await readFile(join(this.profile, "preferences.json"), "utf-8")
      );
      return AppearanceSchema.parse(input).theme;
    }).pipe(Effect.catchCause(() => Effect.succeed("light" as const)));
  }
  set(input: unknown): Effect.Effect<Result<{ theme: Theme }>> {
    const parsed = AppearanceSchema.safeParse(input);
    if (!parsed.success) {
      return Effect.succeed(
        failure("VALIDATION", "Choose light or dark mode.")
      );
    }
    const temporary = join(this.profile, `preferences.${randomUUID()}.tmp`);
    return Semaphore.withPermits(
      this.serial,
      1,
      Effect.tryPromise(async () => {
        await mkdir(this.profile, { recursive: true });
        await writeFile(temporary, JSON.stringify(parsed.data), "utf-8");
        await rename(temporary, join(this.profile, "preferences.json"));
        return { ok: true as const, value: parsed.data };
      }).pipe(
        Effect.catchCause(() =>
          Effect.succeed(
            failure(
              "STORAGE",
              "Your appearance preference could not be saved. Try the toggle again."
            )
          )
        ),
        Effect.ensuring(
          Effect.tryPromise(() => rm(temporary, { force: true })).pipe(
            Effect.catchCause(() => Effect.void)
          )
        )
      )
    );
  }
}
