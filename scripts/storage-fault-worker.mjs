import Database from "better-sqlite3";

const [file, action] = process.argv.slice(2);
if (
  !file ||
  !["fail", "recover"].includes(action) ||
  !process.versions.electron
) {
  throw new Error(
    "The fault fixture requires Electron, a database file and fail/recover."
  );
}
const db = new Database(file);
try {
  db.transaction(() => {
    const tables = db
      .prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('libraries', 'songs')"
      )
      .all();
    for (const { name } of tables) {
      for (const operation of ["INSERT", "UPDATE"]) {
        const trigger = `test_fail_${name}_${operation.toLowerCase()}`;
        db.exec(
          action === "fail"
            ? `CREATE TRIGGER IF NOT EXISTS ${trigger} BEFORE ${operation} ON ${name} BEGIN SELECT RAISE(ABORT, 'test write failure'); END`
            : `DROP TRIGGER IF EXISTS ${trigger}`
        );
      }
    }
  })();
} finally {
  db.close();
}
