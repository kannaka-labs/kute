"""Does ranking by held-out savings put better patterns first?

    python -X utf8 examples/ui-events/ranking.py --kute KUTE --glyphs GLYPHS_REPO --work WORK \\
        [--size small|full] [--seed N ...] [--report FILE]

For every seed the made-up corpus of README.md is made again. Sequences of
2 to 8 events are looked for in the training events, one record per
workflow, and listed in four orders:

* counter: how often a run occurs, seen 5 times or more, no KUTE;
* counter, 2 and 3 only: the same, told how long the planted ones are;
* evidence: `kute discover`, support times cohesion;
* savings: `kute discover --rank-on` the validation events.

Scored on the first 10 and 100: runs that are exactly a planted motif,
runs that hold one, planted motifs held by any run of the list, and the
share of the test events inside a listed run. The ranking was chosen on
seed 1. Other seeds were first made after that.
"""
import argparse
import collections
import json
import pathlib
import time

import ui_events as ui
from grouped import REPO, source

SEEDS = (1, 2, 3, 4)
LONGEST = 8


def workflows(stream):
    return [[stream.symbols[i] for i in g] for g in stream.by_workflow().values()]


def covered(runs, records):
    """Longest first at each place, as kute's coverage."""
    runs, inside = {tuple(r) for r in runs}, 0
    for r in records:
        i = 0
        while i < len(r):
            n = next((n for n in range(min(LONGEST, len(r) - i), 1, -1) if tuple(r[i:i + n]) in runs), 0)
            inside += n
            i += n or 1
    return round(inside / sum(map(len, records)), 4)


def holds(run, part):
    return any(run[i:i + len(part)] == part for i in range(len(run) - len(part) + 1))


def one_seed(args, bench, seed):
    folder = bench.work / "ranking" / f"{args.size}-{seed}"
    ui.node(pathlib.Path(args.glyphs).resolve() / "events/generate.mjs", "--size", args.size, "--seed", seed, "--out", folder)
    streams = {name: ui.Stream(folder / f"{name}.jsonl") for name in ("train", "validation", "test")}
    truth = json.loads((folder / "truth.json").read_text(encoding="utf-8"))
    for name in ("train", "validation"):
        s = streams[name]
        bench.write(f"ranking/{name}-{seed}.jsonl", b"".join(ui.canon({"workflow": r["workflow"], "t": r["t"], "event": e}) + b"\n" for r, e in zip(s.records, s.symbols)))
    train, test = workflows(streams["train"]), workflows(streams["test"])
    counts = collections.Counter(tuple(r[i:i + n]) for r in train for n in range(2, LONGEST + 1) for i in range(len(r) - n + 1))
    counted = sorted((p for p, n in counts.items() if n >= 5), key=lambda p: (-counts[p], p))
    motifs = [list(m) for m in truth["motifs"].values()]
    planted = {p for p in counted if len(p) <= 3 and [ui.Format.shape(e) for e in p] in motifs}

    bench.write("ranking/schema.json", ui.canon({"symbol_field": "event", "group_fields": ["workflow"], "time_field": "t", "time_unit": "milliseconds"}))
    common = ["discover", "--input", f"ranking/train-{seed}.jsonl", "--grouped-schema", "ranking/schema.json", "--allow-open", "--window", 0, "--top", 100000]
    found, seconds, savings = {}, {}, None
    for name, extra in (("evidence", []), ("savings", ["--rank-on", f"ranking/validation-{seed}.jsonl"])):
        report = bench.run(*common, *extra).json()
        found[name] = [tuple(p["symbols"]) for p in report["discovery"]["patterns"]]
        seconds[name] = round(report["discover_seconds"], 3)
        savings = report["ranking"] or savings
    if set(found["evidence"]) != set(found["savings"]):
        raise SystemExit("the two orders do not hold the same patterns")

    def score(runs):
        out = {"runs": len(runs)}
        for k in (10, 100):
            top = runs[:k]
            held = [p for p in planted if any(holds(r, p) for r in top)]
            out[f"first {k}"] = {"exactly_planted": sum(r in planted for r in top), "hold_a_planted": sum(any(holds(r, p) for p in planted) for r in top),
                                 "planted_held": len(held), "test_events_covered": covered(top, test)}
        out["planted_held_by_all"] = sum(any(holds(r, p) for r in runs) for p in planted)
        return out

    lists = {"counter": counted, "counter, 2 and 3 only": [p for p in counted if len(p) <= 3], **found}
    return {
        "events": {name: len(s.symbols) for name, s in streams.items()}, "train_sha256": ui.sha((folder / "train.jsonl").read_bytes()), "planted": len(planted),
        "orders": {name: score(runs) for name, runs in lists.items()},
        "savings": {k: savings[k] for k in ("plain_bits", "encoded_bits", "dictionary_bits", "not_chosen")} | {"chosen": len(savings["chosen"])},
        "discover_seconds": seconds,
        "first_ten": {name: [{"thing": ui.Format.thing(r[0]).split(".")[-1], "shapes": [ui.Format.shape(e) for e in r], "count": counts[r], "planted": r in planted} for r in runs[:10]] for name, runs in lists.items()},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--kute", required=True)
    parser.add_argument("--glyphs", required=True)
    parser.add_argument("--work", required=True)
    parser.add_argument("--size", default="small", choices=sorted(ui.MESSAGES))
    parser.add_argument("--seed", type=int, nargs="+", default=SEEDS)
    parser.add_argument("--report")
    args = parser.parse_args()
    started, work = time.perf_counter(), pathlib.Path(args.work).resolve()
    if any((d / ".git").exists() for d in (work, *work.parents)):
        raise SystemExit("--work is inside a git repository; choose a folder outside any repository")
    bench = ui.Bench(args.kute, work)
    seeds = {seed: one_seed(args, bench, seed) for seed in args.seed}
    report = {"what": "KUT-05: orders of the same discovered patterns, scored against the planted ones and on test events. Made-up data.", "size": args.size,
              "chosen_on_seed": 1, "source": source(REPO), "generator": source(args.glyphs), "kute_sha256": ui.sha(pathlib.Path(bench.kute).read_bytes()),
              "seeds": seeds, "seconds": round(time.perf_counter() - started, 1)}
    target = pathlib.Path(args.report) if args.report else work / f"ranking-{args.size}.json"
    target.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8", newline="\n")
    for seed, r in seeds.items():
        print(f"seed {seed}: {r['planted']} planted, {r['savings']['chosen']} chosen")
        for name, s in r["orders"].items():
            print(f"  {name:22}", *(f"| {k}: exact {v['exactly_planted']:2} hold {v['hold_a_planted']:3} held {v['planted_held']:3} covered {v['test_events_covered']:.3f}" for k, v in s.items() if k.startswith("first")))


if __name__ == "__main__":
    main()
