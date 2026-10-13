import { createContext } from "preact";
import type { ComponentChildren } from "preact";
import { useContext, useEffect, useState } from "preact/hooks";
import type { Msg, Task } from "./api";

export type Answer = Record<string, unknown>;
type Props<K extends Task["kind"]> = {
  task: Extract<Task, { kind: K }>;
  onAnswer: (a: Answer) => void;
  disabled: boolean;
};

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

/** Lets the heading of any task render the skip button without threading props through. */
export const SkipContext = createContext<{ skip: () => void; disabled: boolean }>({ skip: () => {}, disabled: true });

function Head({ children }: { children: ComponentChildren }) {
  const { skip, disabled } = useContext(SkipContext);
  return (
    <div class="head">
      <h2>{children}</h2>
      <button class="skip" disabled={disabled} onClick={skip}>skip (no points)</button>
    </div>
  );
}

const Text = ({ children }: { children: string }) => <div class="text">{children}</div>;

function Choice(p: { label: string; hint: string; onPick: () => void; disabled: boolean; children: string }) {
  return (
    <button class="choice" disabled={p.disabled} onClick={p.onPick}>
      <span class="key">{p.hint}</span>
      <span class="label">{p.label}</span>
      <Text>{p.children}</Text>
    </button>
  );
}

function Chat({ msgs }: { msgs: Msg[] }) {
  return (
    <div class="chat">
      {msgs.map((m) => (
        <div class={`bubble ${m.role}`}>
          <Text>{m.content}</Text>
        </div>
      ))}
    </div>
  );
}

export function CompletionPref({ task, onAnswer, disabled }: Props<"completion_pref">) {
  const { context, a, b } = task.payload;
  useKeys((k) => {
    if (disabled) return;
    if (k === "1" || k === "a" || k === "arrowleft") onAnswer({ choice: "a" });
    if (k === "2" || k === "b" || k === "arrowright") onAnswer({ choice: "b" });
  }, [task.id, disabled]);
  return (
    <>
      <Head>Which reply is better?</Head>
      <Chat msgs={context} />
      <div class="choices two">
        <Choice label="A" hint="1" disabled={disabled} onPick={() => onAnswer({ choice: "a" })}>{a}</Choice>
        <Choice label="B" hint="2" disabled={disabled} onPick={() => onAnswer({ choice: "b" })}>{b}</Choice>
      </div>
    </>
  );
}

export function Pairwise({ task, onAnswer, disabled }: Props<"pairwise">) {
  const { criterion, a, b } = task.payload;
  useKeys((k) => {
    if (disabled) return;
    if (k === "1" || k === "a" || k === "arrowleft") onAnswer({ choice: "a" });
    if (k === "2" || k === "b" || k === "arrowright") onAnswer({ choice: "b" });
  }, [task.id, disabled]);
  return (
    <>
      <Head>Which passage is {criterion ? <em>{criterion}</em> : "better"}?</Head>
      <div class="choices two">
        <Choice label="A" hint="1" disabled={disabled} onPick={() => onAnswer({ choice: "a" })}>{a}</Choice>
        <Choice label="B" hint="2" disabled={disabled} onPick={() => onAnswer({ choice: "b" })}>{b}</Choice>
      </div>
    </>
  );
}

export function Rank4({ task, onAnswer, disabled }: Props<"rank4">) {
  const { quality, items } = task.payload;
  useKeys((k) => {
    if (disabled) return;
    const i = ["1", "2", "3", "4"].indexOf(k);
    if (i >= 0) onAnswer({ choice: i });
  }, [task.id, disabled]);
  return (
    <>
      <Head>Which is the most <em>{quality}</em>?</Head>
      <div class="choices four">
        {items.map((t, i) => (
          <Choice label={String(i + 1)} hint={String(i + 1)} disabled={disabled} onPick={() => onAnswer({ choice: i })}>
            {t}
          </Choice>
        ))}
      </div>
    </>
  );
}

export function Multilabel({ task, onAnswer, disabled }: Props<"multilabel">) {
  const { text, qualities } = task.payload;
  const [vals, setVals] = useState<Record<string, boolean>>({});
  useEffect(() => setVals({}), [task.id]);
  const done = qualities.every((q) => q in vals);
  const submit = (v: Record<string, boolean>) => onAnswer({ answers: v });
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
      <div class="passage"><Text>{text}</Text></div>
      <div class="qualities">
        {qualities.map((q) => (
          <div class="quality">
            <span>{q}</span>
            <div class="yn">
              <button class={vals[q] === true ? "on yes" : ""} onClick={() => setVals({ ...vals, [q]: true })}>
                yes<span class={q === active ? "key" : "key off"}>1</span>
              </button>
              <button class={vals[q] === false ? "on no" : ""} onClick={() => setVals({ ...vals, [q]: false })}>
                no<span class={q === active ? "key" : "key off"}>2</span>
              </button>
            </div>
          </div>
        ))}
      </div>
      <div class="actions">
        <button class="secondary" disabled={last === undefined || disabled} onClick={back}>
          Back<span class="key">3</span>
        </button>
        <button class="primary" disabled={!done || disabled} onClick={() => submit(vals)}>
          Submit<span class="key">4</span>
        </button>
      </div>
    </>
  );
}

export function TaskView(p: { task: Task; onAnswer: (a: Answer) => void; disabled: boolean }) {
  const { task } = p;
  switch (task.kind) {
    case "completion_pref": return <CompletionPref {...p} task={task} />;
    case "pairwise": return <Pairwise {...p} task={task} />;
    case "rank4": return <Rank4 {...p} task={task} />;
    case "multilabel": return <Multilabel {...p} task={task} />;
  }
}
