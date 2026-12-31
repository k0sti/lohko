// The rooms process never waits for synthesis. Only the local service account
// can create the socket in the systemd runtime directory.
export type Line = { world: string; id: number; account: string; text?: string; grant?: { address: string; token: string } };
export const socketPath = "/run/lohko-voices/lines.sock";

export function forward(path = socketPath) {
  let pending = Promise.resolve(), count = 0;
  return (line: Line) => {
    if (count >= 64 && line.text) return;
    count++;
    pending = pending.then(async () => {
      await fetch("http://localhost/line", { unix: path, method: "POST", body: JSON.stringify(line),
        redirect: "error", signal: AbortSignal.timeout(1000) });
    }).catch(() => {}).finally(() => { count--; });
  };
}
