import type { ComponentChildren } from "preact";
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { ApiError, api, getToken, setToken, type Me, type Task, type Theme } from "./api";
import { maybeFinishLogin, startLogin } from "./auth";
import { Stamp, TaskContext, TaskView, type Answer } from "./tasks";
import { THEMES, applyTheme, cachedTheme } from "./theme";

const KINDS: [string, string][] = [
  ["", "All"],
  ["completion_pref", "Replies"],
  ["pairwise", "A/B"],
  ["rank4", "Pick 1 of 4"],
  ["multilabel", "Yes/no"],
];

// How long a pick stays on screen before the next task; the station's stamp needs a moment to land.
const SHOW_PICK_MS = { reading: 250, station: 700 };

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export function App() {
  const [authed, setAuthed] = useState(!!getToken());
  const [headerAuth, setHeaderAuth] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [theme, setThemeState] = useState(cachedTheme);
  const setTheme = useCallback((t: Theme) => { applyTheme(t); setThemeState(t); }, []);
  const skin = theme === "station" ? "station" : "reading";

  useEffect(() => {
    (async () => {
      if ((await api.config()).auth === "header") setHeaderAuth(true);
      else if (await maybeFinishLogin()) setAuthed(true);
    })()
      .catch((e) => setError(String(e.message ?? e)))
      .finally(() => setReady(true));
  }, []);

  if (!ready) return <main class={`${skin} center`}>…</main>;
  if (headerAuth) return <Labeler theme={theme} setTheme={setTheme} />;
  if (!authed)
    return (
      <main class={`${skin} center`}>
        <h1>label</h1>
        <p>Help train classifiers by picking the better answer. Every label earns a point.</p>
        <button class="submit" onClick={() => startLogin().then((ok) => ok && setAuthed(true)).catch((e) => setError(String(e.message ?? e)))}>
          Sign in with Pocket ID
        </button>
        {error && <p class="error">{error}</p>}
      </main>
    );
  return (
    <Labeler theme={theme} setTheme={setTheme}
      onLogout={() => { api.logout().catch(() => {}); setToken(null); setAuthed(false); }} />
  );
}

function Labeler({ theme, setTheme, onLogout }: { theme: Theme; setTheme: (t: Theme) => void; onLogout?: () => void }) {
  const [me, setMe] = useState<Me | null>(null);
  const [task, setTask] = useState<Task | null | undefined>(undefined); // undefined = loading
  const [kind, setKind] = useState("");
  const [busy, setBusy] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const [settings, setSettings] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [flash, setFlash] = useState(0);
  const shownAt = useRef(0);
  const station = theme === "station";

  const handleErr = useCallback((e: unknown) => {
    if (e instanceof ApiError && e.status === 401 && onLogout) return onLogout();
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

  useEffect(() => {
    api.me().then((m) => { setMe(m); setTheme(m.theme); }).catch(handleErr);
  }, []);
  useEffect(() => { setTask(undefined); load(); }, [kind]);

  const answer = async (a: Answer, pick: string | null) => {
    if (!task || busy) return;
    const latency = Math.round(performance.now() - shownAt.current);
    setBusy(true);
    setPicked(pick);
    try {
      const [m] = await Promise.all([api.label(task.id, a, latency), pick && sleep(SHOW_PICK_MS[station ? "station" : "reading"])]);
      if (!a.skip) setFlash((n) => n + 1);
      setMe(m);
      await load();
    } catch (e) {
      // someone else may have filled the task, or we double-submitted: just move on
      if (e instanceof ApiError && e.status === 409) await load(); else handleErr(e);
    } finally { setBusy(false); setPicked(null); }
  };

  const pickTheme = (t: Theme) => {
    setTheme(t);
    api.settings(t).then(setMe).catch(handleErr);
  };

  const signOut = onLogout && (
    <a href="#" onClick={(e) => { e.preventDefault(); onLogout(); }}>sign out</a>
  );
  const settingsLink = (
    <a href="#" aria-expanded={settings} onClick={(e) => { e.preventDefault(); setSettings(!settings); }}>
      {station ? "preferences" : "settings"}
    </a>
  );

  return (
    <main class={station ? "station" : "reading"}>
      {station ? (
        <>
          <header class="masthead">
            <div class="wordmark">Quality grading station</div>
            <div class="formno">FORM ACME-7 REV. C<br />{settingsLink}{signOut && <> · {signOut}</>}</div>
          </header>
          <div class="fields">
            <Field label="Inspector">{me?.name ?? "–"}</Field>
            <Field label="Sample no.">{task ? String(task.id).padStart(6, "0") : "–"}</Field>
            <Field label="Points"><span key={flash} class={flash ? "pop" : ""}>{me?.balance ?? "–"}</span></Field>
            <Field label="Streak">{me ? `${me.streak} day${me.streak === 1 ? "" : "s"}` : "–"}</Field>
            <Field label="Punch card"><Punches n={me?.balance ?? 0} fresh={flash > 0} /></Field>
          </div>
        </>
      ) : (
        <header class="masthead">
          <div class="wordmark">label</div>
          <div class="tally">
            <strong key={flash} class={flash ? "pop" : ""}>{me?.balance ?? "–"}</strong> points
            {!!me?.streak && <> · {me.streak}-day streak</>}
            {" · "}{me?.name} · {settingsLink}{signOut && <> · {signOut}</>}
          </div>
        </header>
      )}
      {settings ? (
        <Settings theme={theme} onPick={pickTheme} onClose={() => setSettings(false)} station={station} />
      ) : (
        <>
          <nav class="kinds" aria-label="Task kind">
            {KINDS.map(([k, l]) => (
              <button aria-pressed={kind === k} onClick={() => setKind(k)}>{l}</button>
            ))}
          </nav>
          {error && <p class="error">{error}</p>}
          {task === undefined ? (
            <p class="center">loading…</p>
          ) : task === null ? (
            station ? (
              <div class="all-clear"><Stamp note="No samples pending">All clear</Stamp></div>
            ) : (
              <p class="center done">Nothing left to label right now. Thank you!</p>
            )
          ) : (
            <section class="task" key={task.id}>
              <TaskContext.Provider value={{ answer, skip: () => answer({ skip: true }, null), disabled: busy, picked, station }}>
                <TaskView task={task} />
              </TaskContext.Provider>
            </section>
          )}
        </>
      )}
    </main>
  );
}

function Field({ label, children }: { label: string; children: ComponentChildren }) {
  return (
    <div class="field">
      <label>{label}</label>
      <div class="v">{children}</div>
    </div>
  );
}

/** Ten holes per card; the newest one animates in when a label lands. */
function Punches({ n, fresh }: { n: number; fresh: boolean }) {
  const on = n % 10;
  return (
    <div class="punch" role="img" aria-label={`${on} of 10 punched`}>
      {Array.from({ length: 10 }, (_, i) => (
        <i key={`${n}-${i}`} class={i < on ? (fresh && i === on - 1 ? "p new" : "p") : ""} />
      ))}
    </div>
  );
}

function Settings(p: { theme: Theme; onPick: (t: Theme) => void; onClose: () => void; station: boolean }) {
  return (
    <section class="settings">
      <div class="head">
        <h2>{p.station ? "Inspector preferences" : "Settings"}</h2>
        <button class="skip" onClick={p.onClose}>Done</button>
      </div>
      <fieldset class="looks">
        <legend>Look</legend>
        {THEMES.map((t) => (
          <label class="look">
            <input type="radio" name="theme" checked={p.theme === t.id} onChange={() => p.onPick(t.id)} />
            <span class={`swatch ${t.id}`} aria-hidden="true" />
            <span><strong>{t.name}</strong><small>{t.about}</small></span>
          </label>
        ))}
      </fieldset>
    </section>
  );
}
