import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { ApiError, api, getToken, setToken, type Me, type Task } from "./api";
import { maybeFinishLogin, startLogin } from "./auth";
import { SkipContext, TaskView, type Answer } from "./tasks";

const KINDS: [string, string][] = [
  ["", "all"],
  ["completion_pref", "replies"],
  ["pairwise", "A/B"],
  ["rank4", "pick 1 of 4"],
  ["multilabel", "yes/no"],
];

export function App() {
  const [authed, setAuthed] = useState(!!getToken());
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    maybeFinishLogin()
      .then((ok) => ok && setAuthed(true))
      .catch((e) => setError(String(e.message ?? e)))
      .finally(() => setReady(true));
  }, []);

  if (!ready) return <main class="center">…</main>;
  if (!authed)
    return (
      <main class="center">
        <h1>label</h1>
        <p>Help train classifiers by picking the better answer. Every label earns a point.</p>
        <button class="primary" onClick={() => startLogin().then((ok) => ok && setAuthed(true)).catch((e) => setError(String(e.message ?? e)))}>
          Sign in with Pocket ID
        </button>
        {error && <p class="error">{error}</p>}
      </main>
    );
  return <Labeler onLogout={() => { api.logout().catch(() => {}); setToken(null); setAuthed(false); }} />;
}

function Labeler({ onLogout }: { onLogout: () => void }) {
  const [me, setMe] = useState<Me | null>(null);
  const [task, setTask] = useState<Task | null | undefined>(undefined); // undefined = loading
  const [kind, setKind] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [flash, setFlash] = useState(0);
  const shownAt = useRef(0);

  const handleErr = useCallback((e: unknown) => {
    if (e instanceof ApiError && e.status === 401) return onLogout();
    setError(e instanceof Error ? e.message : String(e));
  }, [onLogout]);

  const load = useCallback(async () => {
    try {
      const r = await api.next(kind || undefined);
      shownAt.current = performance.now();
      setTask(r.task);
      setError(null);
    } catch (e) { handleErr(e); }
  }, [kind, handleErr]);

  useEffect(() => { api.me().then(setMe).catch(handleErr); }, []);
  useEffect(() => { setTask(undefined); load(); }, [kind]);

  const answer = async (a: Answer) => {
    if (!task || busy) return;
    setBusy(true);
    try {
      const m = await api.label(task.id, a, Math.round(performance.now() - shownAt.current));
      if (!a.skip) setFlash((n) => n + 1);
      setMe(m);
      await load();
    } catch (e) {
      // someone else may have filled the task, or we double-submitted: just move on
      if (e instanceof ApiError && e.status === 409) await load(); else handleErr(e);
    } finally { setBusy(false); }
  };

  return (
    <main>
      <header>
        <div class="stats">
          <strong key={flash} class={flash ? "pop" : ""}>{me?.balance ?? "–"}</strong> pts
          {!!me?.streak && <span class="streak"> · {me.streak}-day streak</span>}
        </div>
        <div class="who">{me?.name} · <a href="#" onClick={(e) => { e.preventDefault(); onLogout(); }}>sign out</a></div>
      </header>
      <nav class="kinds">
        {KINDS.map(([k, l]) => (
          <button class={kind === k ? "on" : ""} onClick={() => setKind(k)}>{l}</button>
        ))}
      </nav>
      {error && <p class="error">{error}</p>}
      {task === undefined ? (
        <p class="center">loading…</p>
      ) : task === null ? (
        <p class="center">Nothing left to label right now. Thank you! ✨</p>
      ) : (
        <section key={task.id}>
          <SkipContext.Provider value={{ skip: () => answer({ skip: true }), disabled: busy }}>
            <TaskView task={task} onAnswer={answer} disabled={busy} />
          </SkipContext.Provider>
        </section>
      )}
    </main>
  );
}
