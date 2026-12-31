import { Database } from "bun:sqlite";

// One per standing world, independent of chat connections, host processes and save rollbacks.
// Only verified account IDs go here. Anonymous players always block the picture while present.
export class CameraPrivacy {
  private db?: Database;
  private denied = new Set<string>();
  private words = new Set<string>();
  private failed = false;

  constructor(path?: string) {
    if (!path) return; // In-memory fixtures only.
    try {
      this.db = new Database(path);
      this.db.exec("CREATE TABLE IF NOT EXISTS refusals(account TEXT PRIMARY KEY)");
      this.db.exec("CREATE TABLE IF NOT EXISTS video_words(account TEXT PRIMARY KEY)");
      for (const { account } of this.db.query<{ account: string }, []>("SELECT account FROM video_words").all())
        this.words.add(account);
      for (const { account } of this.db.query<{ account: string }, []>("SELECT account FROM refusals").all())
        this.denied.add(account);
    } catch { this.fault(); }
  }

  private fault() {
    this.failed = true;
    console.error("Camera disabled: cannot store filming preferences.");
  }

  get blocked() { return this.failed || this.denied.size > 0; }
  refuses(id: string) { return this.failed || this.denied.has(id); }
  set(id: string, refuse: boolean) {
    if (this.failed || refuse === this.denied.has(id)) return;
    try {
      this.db?.run(refuse ? "INSERT OR IGNORE INTO refusals VALUES (?)" : "DELETE FROM refusals WHERE account = ?", [id]);
      if (refuse) this.denied.add(id);
      else this.denied.delete(id);
    } catch { this.fault(); }
  }
  showsWords(id: string) { return !this.failed && this.words.has(id); }
  showWords(id: string, on: boolean) {
    if (this.failed || on === this.words.has(id)) return;
    try {
      this.db?.run(on ? "INSERT OR IGNORE INTO video_words VALUES (?)" : "DELETE FROM video_words WHERE account = ?", [id]);
      if (on) this.words.add(id);
      else this.words.delete(id);
    } catch { this.fault(); }
  }
  close() { this.db?.close(); }
}
