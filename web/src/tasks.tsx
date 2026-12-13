import { createContext } from "preact";
import type { ComponentChildren } from "preact";
import { useContext, useEffect, useState } from "preact/hooks";
import type { Msg, Task } from "./api";

export type Answer = Record<string, unknown>;
type Props<K extends Task["kind"]> = { task: Extract<Task, { kind: K }> };

function useKeys(handler: (key: string) => void, deps: unknown[]) {
  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      handler(e.key.toLowerCase());
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, deps);
}

/**
 * What every task view needs from the labeler, without threading props through. `picked` names the
 * option just chosen (`a`, `b`, `0`..`3`, or `submit`) so it can be marked while the label saves.
 */
export const TaskContext = createContext<{
  answer: (a: Answer, picked: string) => void;
  skip: () => void;
  disabled: boolean;
  picked: string | null;
  station: boolean;
}>({ answer: () => {}, skip: () => {}, disabled: true, picked: null, station: false });

function Head({ children }: { children: ComponentChildren }) {
  const { skip, disabled, station } = useContext(TaskContext);
  return (
    <div class="head">
      <h2>{children}</h2>
      <button class="skip" disabled={disabled} onClick={skip}>
        {station ? "Reject sample · no points" : "Skip (no points)"}
      </button>
    </div>
  );
}

/** Paragraphs split on blank lines, with `inline code`. */
function Prose({ children }: { children: string }) {
  return (
    <div class="prose">
      {children.split(/\n\s*\n/).map((p) => (
        <p>{p.replace(/^\n+|\n+$/g, "").split(/(`[^`\n]+`)/).map((s, i) => (i % 2 ? <code>{s.slice(1, -1)}</code> : s))}</p>
      ))}
    </div>
  );
}

export function Stamp({ children, note = "Inspected" }: { children: ComponentChildren; note?: string }) {
  return (
    <div class="stamp" aria-hidden="true">
      {children}
      <small>{note}</small>
    </div>
  );
}

function Page(p: { noun: string; letter: "A" | "B"; hint: string; children: string }) {
  const { answer, disabled, picked, station } = useContext(TaskContext);
  const act = p.letter.toLowerCase();
  const chosen = picked === act;
  return (
    <button class={chosen ? "page chosen" : "page"} disabled={disabled} onClick={() => answer({ choice: act }, act)}>
      <div class="folio">
        {station ? <><span>Specimen {p.letter}</span><span class="key">{p.hint}</span></> : `${p.noun} ${p.letter}`}
      </div>
      <Prose>{p.children}</Prose>
      <div class="pick">Prefer {p.letter}<span class="key">{p.hint}</span></div>
      {chosen && station && <Stamp>Grade {p.letter}</Stamp>}
    </button>
  );
}

const SPEAKERS = {
  reading: { user: "User", assistant: "Assistant", system: "System" },
  station: { user: "Customer", assistant: "Staff", system: "Management" },
};

function Transcript({ msgs }: { msgs: Msg[] }) {
  const { station } = useContext(TaskContext);
  const names = station ? SPEAKERS.station : SPEAKERS.reading;
  return (
    <div class="transcript">
      {station && <div class="ticket">Order ticket</div>}
      {msgs.map((m, i) => {
        const last = i === msgs.length - 1 ? " last" : "";
        return (
          <>
            <div class={`who${last}`}>{names[m.role]}</div>
            <div class={`said${last}`}><Prose>{m.content}</Prose></div>
          </>
        );
      })}
    </div>
  );
}

function useAB(task: Task) {
  const { answer, disabled } = useContext(TaskContext);
  useKeys((k) => {
    if (disabled) return;
    if (k === "1" || k === "a" || k === "arrowleft") answer({ choice: "a" }, "a");
    if (k === "2" || k === "b" || k === "arrowright") answer({ choice: "b" }, "b");
  }, [task.id, disabled]);
}

export function CompletionPref({ task }: Props<"completion_pref">) {
  const { context, a, b } = task.payload;
  useAB(task);
  return (
    <>
      <Head>Which reply is better?</Head>
      <Transcript msgs={context} />
      <div class="pages two">
        <Page noun="Reply" letter="A" hint="1">{a}</Page>
        <Page noun="Reply" letter="B" hint="2">{b}</Page>
      </div>
    </>
  );
}

export function Pairwise({ task }: Props<"pairwise">) {
  const { criterion, a, b } = task.payload;
  useAB(task);
  return (
    <>
      <Head>Which passage is {criterion ? <em>{criterion}</em> : "better"}?</Head>
      <div class="pages two">
        <Page noun="Passage" letter="A" hint="1">{a}</Page>
        <Page noun="Passage" letter="B" hint="2">{b}</Page>
      </div>
    </>
  );
}

export function Rank4({ task }: Props<"rank4">) {
  const { quality, items } = task.payload;
  const { answer, disabled, picked, station } = useContext(TaskContext);
  useKeys((k) => {
    if (disabled) return;
    const i = ["1", "2", "3", "4"].indexOf(k);
    if (i >= 0) answer({ choice: i }, String(i));
  }, [task.id, disabled]);
  return (
    <>
      <Head>Which is the most <em>{quality}</em>?</Head>
      <div class="ranks">
        {items.map((t, i) => {
          const chosen = picked === String(i);
          return (
            <button class={chosen ? "rank chosen" : "rank"} disabled={disabled} onClick={() => answer({ choice: i }, String(i))}>
              <span class="num">{station ? <><span>Specimen {i + 1}</span><span class="key">{i + 1}</span></> : i + 1}</span>
              <Prose>{t}</Prose>
              {chosen && station && <Stamp>Most {quality}</Stamp>}
            </button>
          );
        })}
      </div>
    </>
  );
}

export function Multilabel({ task }: Props<"multilabel">) {
  const { text, qualities } = task.payload;
  const { answer, disabled, picked, station } = useContext(TaskContext);
  const [vals, setVals] = useState<Record<string, boolean>>({});
  useEffect(() => setVals({}), [task.id]);
  const done = qualities.every((q) => q in vals);
  const submit = (v: Record<string, boolean>) => answer({ answers: v }, "submit");
  // 1 / 2 (yes / no) answer the first unanswered quality, 3 undoes the most
  // recent answer, and 4 submits once everything is answered.
  const active = qualities.find((q) => !(q in vals));
  const last = qualities.findLast((q) => q in vals);
  const back = () => {
    if (last === undefined) return;
    const { [last]: _, ...rest } = vals;
    setVals(rest);
  };
  useKeys((k) => {
    if (disabled) return;
    if ((k === "1" || k === "2") && active !== undefined) setVals({ ...vals, [active]: k === "1" });
    else if (k === "3") back();
    else if (k === "4" && done) submit(vals);
  }, [task.id, disabled, vals]);
  return (
    <>
      <Head>Does this passage have each quality?</Head>
      <div class="passage">
        <Prose>{text}</Prose>
        {picked === "submit" && station && <Stamp>Filed</Stamp>}
      </div>
      <div class="qualities">
        {station && <div class="qhead"><span>Quality</span><span>Yes</span><span>No</span></div>}
        {qualities.map((q) => (
          <div class={q === active ? "quality active" : "quality"}>
            <span class="q">{q}</span>
            <div class="yn">
              <button class={vals[q] === true ? "on yes" : "yes"} aria-label={`${q}: yes`} disabled={disabled}
                onClick={() => setVals({ ...vals, [q]: true })}>
                Yes<span class={q === active ? "key" : "key off"}>1</span>
              </button>
              <button class={vals[q] === false ? "on no" : "no"} aria-label={`${q}: no`} disabled={disabled}
                onClick={() => setVals({ ...vals, [q]: false })}>
                No<span class={q === active ? "key" : "key off"}>2</span>
              </button>
            </div>
          </div>
        ))}
      </div>
      <div class="actions">
        <button class="submit" disabled={!done || disabled} onClick={() => submit(vals)}>
          {station ? "File report" : "Submit"}<span class="key">4</span>
        </button>
        <button class="back" disabled={last === undefined || disabled} onClick={back}>
          {station ? "Strike last" : "Undo"}<span class="key">3</span>
        </button>
      </div>
    </>
  );
}

export function TaskView({ task }: { task: Task }) {
  switch (task.kind) {
    case "completion_pref": return <CompletionPref task={task} />;
    case "pairwise": return <Pairwise task={task} />;
    case "rank4": return <Rank4 task={task} />;
    case "multilabel": return <Multilabel task={task} />;
  }
}
