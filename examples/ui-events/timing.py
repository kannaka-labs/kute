"""Is a change in timing, in rate or in order noticed, and by what name?

    python -X utf8 examples/ui-events/timing.py --kute KUTE --glyphs GLYPHS_REPO --work WORK \\
        [--pair REFERENCE:NEW ...] [--report FILE]

The training events of one seed are the reference; duration bins are fitted
on them. New windows of 150 workflows are cut from the training events of
another seed, and in each exactly one thing is changed:

* nothing; or only the order in which the lines are stored;
* timing: every wait inside a workflow is so many times as long;
* rate: workflows start so many times as fast, each otherwise as it was;
* order, retries: this share of the workflows is replaced by ones with a
  retry, of the same thing and at the same time, with their own waits;
* order, swap: in this share two neighbouring events change places and the
  waits stay where they were.

`kute events compare` answers for each window. Beside it stands a plain
rival without KUTE: the median wait, the starts per hour and the share of
waits that end in a failure, each called changed when it lies further from
the middle than all but 1% of the reference's own windows.

Settled before any run: 4 bins, steps seen 20 times, one alarm in a hundred
for each question. A first version drew workflows at random and used windows
of 300; seeds 1 to 4 showed its faults (GROUPED.md). The seeds here were
first made after it was replaced.
"""
import argparse
import collections
import concurrent.futures
import json
import pathlib
import random
import statistics
import time

import ui_events as ui
from grouped import REPO, source

WINDOW = 150
ALPHA = 0.01
PAIRS = ("5:6", "6:7", "7:8", "8:5")
FACTORS = (1.1, 1.25, 1.5, 2)
SHARES = (0.05, 0.1, 0.2, 0.4)
QUESTIONS = ("order", "timing", "rate")


def workflows(folder):
    """(name, start, [event], [time since the start]), by start."""
    s = ui.Stream(folder / "train.jsonl")
    out = []
    for g in s.by_workflow().values():
        r = s.records[g[0]]
        out.append((r["workflow"], r["t"], [s.symbols[i] for i in g], [s.records[i]["t"] - r["t"] for i in g]))
    return sorted(out, key=lambda w: (w[1], w[0]))


def lines(flows, shuffle=None):
    out = [(start + t, name, n, e) for name, start, events, times in flows for n, (e, t) in enumerate(zip(events, times))]
    out.sort()
    if shuffle:
        shuffle.shuffle(out)
    return "".join(f'{{"workflow":"{name}","seq":{n},"t":{t},"event":"{e}"}}\n' for t, name, n, e in out).encode()


def slower(flows, factor):
    return [(name, start, events, [round(t * factor) for t in times]) for name, start, events, times in flows]


def faster(flows, factor):
    first = flows[0][1]
    return [(name, first + round((start - first) / factor), events, times) for name, start, events, times in flows]


def retries(flows, share, rng, donors):
    out = []
    for name, start, events, times in flows:
        if rng.random() < share:
            _, _, events, times = rng.choice(donors[ui.Format.thing(events[0])])
        out.append((name, start, events, times))
    return out


def swapped(flows, share, rng):
    out = []
    for name, start, events, times in flows:
        places = [i for i in range(1, len(events) - 1) if events[i] != events[i + 1]]
        if places and rng.random() < share:
            i = rng.choice(places)
            events = events[:i] + [events[i + 1], events[i]] + events[i + 2:]
        out.append((name, start, events, times))
    return out


def plain(flows):
    """What anyone would look at first."""
    waits = [b - a for _, _, _, times in flows for a, b in zip(times, times[1:])]
    failed = sum(ui.Format.shape(e) == "failed" for _, _, events, _ in flows for e in events)
    return {"order": failed / len(waits), "timing": statistics.median(waits), "rate": 1 / max(1, flows[-1][1] - flows[0][1])}


class Rival:
    def __init__(self, reference):
        windows = [plain(reference[i:i + WINDOW]) for i in range(0, len(reference) - WINDOW + 1, WINDOW)]
        self.middle = {q: statistics.median(w[q] for w in windows) for q in QUESTIONS}
        self.far = {q: sorted(abs(w[q] - self.middle[q]) for w in windows) for q in QUESTIONS}

    def __call__(self, flows):
        now = plain(flows)
        out = {}
        for q in QUESTIONS:
            as_far = sum(d >= abs(now[q] - self.middle[q]) for d in self.far[q])
            out[q] = (1 + as_far) / (1 + len(self.far[q])) <= ALPHA
        return out


def one_pair(args, bench, pair, summary):
    seeds = [int(s) for s in pair.split(":")]
    streams = []
    for seed in seeds:
        folder = bench.work / "ranking" / f"full-{seed}"
        if not (folder / "train.jsonl").exists():
            ui.node(pathlib.Path(args.glyphs).resolve() / "events/generate.mjs", "--size", "full", "--seed", seed, "--out", folder)
        streams.append(workflows(folder))
    reference, new = streams
    rival = Rival(reference)
    bench.write("timing/reference.jsonl", lines(reference))
    bench.write("timing/schema.json", ui.canon({"symbol_field": "event", "group_fields": ["workflow"], "sequence_field": "seq", "sequence_start": 0, "time_field": "t", "time_unit": "milliseconds"}))
    fitted = bench.run("events", "bins", "--input", "timing/reference.jsonl", "--grouped-schema", "timing/schema.json", "--output", "timing/bins.json").json()
    donors = collections.defaultdict(list)
    for w in new:
        if any(ui.Format.shape(e) == "failed" for e in w[2]) and ui.Format.shape(w[2][-1]) == "succeeded":
            donors[ui.Format.thing(w[2][0])].append(w)
    windows = [new[i:i + WINDOW] for i in range(0, len(new) - WINDOW + 1, WINDOW)]
    some = windows[::2]
    rng = random.Random(f"timing {pair}")
    cases = [("unchanged", None, windows, windows), ("stored in another order", None, windows, windows)]
    cases += [("timing", f, some, [slower(w, f) for w in some]) for f in FACTORS]
    cases += [("rate", f, some, [faster(w, f) for w in some]) for f in FACTORS]
    cases += [("order, retries", s, some, [retries(w, s, rng, donors) for w in some]) for s in SHARES]
    cases += [("order, swap", s, some, [swapped(w, s, rng) for w in some]) for s in SHARES]
    answers = {}

    def ask(number):
        """The program's answers for one case. Several at once, so no times are kept."""
        kind, _, _, changed = cases[number]
        names = [f"timing/case-{number}-{i}.jsonl" for i in range(len(changed))]
        shuffle = random.Random(f"stored {pair}") if kind.startswith("stored") else None
        for name, w in zip(names, changed):
            bench.write(name, lines(w, shuffle))
        return bench.run("events", "compare", "--reference", "timing/reference.jsonl", "--grouped-schema", "timing/schema.json", "--duration-bins", "timing/bins.json",
                         "--alpha", ALPHA, "--input", *names).json()

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        asked = list(pool.map(ask, range(len(cases))))
    for (kind, size, _, changed), done in zip(cases, asked):
        found = [i["change"] for i in done["inputs"]]
        answers[kind, size] = found
        row = summary.setdefault((kind, size), {"windows": 0, "kute": collections.Counter(), "plain": collections.Counter()})
        row["windows"] += len(changed)
        for change, w in zip(found, changed):
            said = rival(w)
            for q in QUESTIONS:
                if change[q]["changed"] is None:
                    raise SystemExit(f"no answer about {q}")
                row["kute"][q] += change[q]["changed"]
                row["plain"][q] += said[q]
            row["kute"]["any"] += any(change[q]["changed"] for q in QUESTIONS)
            row["plain"]["any"] += any(said.values())
    if answers["unchanged", None] != answers["stored in another order", None]:
        raise SystemExit("storing the same events in another order changed an answer")
    return {"reference_workflows": len(reference), "reference_windows": len(rival.far["rate"]), "windows": len(windows), "bins": {k: fitted[k] for k in ("steps", "steps_seen", "steps_left_out")},
            "retries_in_new": round(sum(map(len, donors.values())) / len(new), 4)}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--kute", required=True)
    parser.add_argument("--glyphs", required=True)
    parser.add_argument("--work", required=True)
    parser.add_argument("--pair", nargs="+", default=PAIRS)
    parser.add_argument("--report")
    args = parser.parse_args()
    started, work = time.perf_counter(), pathlib.Path(args.work).resolve()
    if any((d / ".git").exists() for d in (work, *work.parents)):
        raise SystemExit("--work is inside a git repository; choose a folder outside any repository")
    bench, summary = ui.Bench(args.kute, work), {}
    pairs = {pair: one_pair(args, bench, pair, summary) for pair in args.pair}
    rows = [{"changed": kind, "by": size, "windows": r["windows"], "kute_says": {q: r["kute"][q] for q in (*QUESTIONS, "any")}, "plain_says": {q: r["plain"][q] for q in (*QUESTIONS, "any")}} for (kind, size), r in summary.items()]
    report = {"what": "KUT-04: windows with one thing changed, and which of three questions says so. Made-up data.", "window_workflows": WINDOW, "alpha": ALPHA, "bins": 4, "min_count": 20,
              "source": source(REPO), "generator": source(args.glyphs), "kute_sha256": ui.sha(pathlib.Path(bench.kute).read_bytes()), "pairs": pairs, "rows": rows, "seconds": round(time.perf_counter() - started, 1)}
    target = pathlib.Path(args.report) if args.report else work / "timing.json"
    target.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(f"{'changed':26}{'windows':>8}   kute: order timing rate any   plain: order timing rate any")
    for r in rows:
        k, p = r["kute_says"], r["plain_says"]
        print(f"{r['changed'] + ' ' + str(r['by'] or ''):26}{r['windows']:8}   " + " ".join(f"{k[q]:6}" for q in k) + "    " + " ".join(f"{p[q]:6}" for q in p))


if __name__ == "__main__":
    main()
