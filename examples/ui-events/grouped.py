"""One record per workflow, beside the baseline it is meant to improve.

    python -X utf8 examples/ui-events/grouped.py --baseline-kute KUTE --baseline-source CHECKOUT \\
        --kute KUTE --example GROUPED_RECORDS --glyphs GLYPHS_REPO --work WORK [--size small|full] [--report FILE]

1. Reproduce: with the program built from the pinned commit, make the
   corpus again from its seed, train at 512 and 4,096 tokens in workflow
   order, list patterns with `kute discover` and with a plain counter, and
   compare every figure with the published report. Differences are listed.
2. Compare: with `crates/kute/examples/grouped_records.rs`, train on the
   same events read as one sequence and as one record per workflow, and
   count the tokens that are used across the edge of a workflow. The
   grouped training is repeated with the events put in order of workflow;
   the file has them in order of time.
3. Limit: train on records with a longest token of 2 to 12 events, or
   none, and take the one with the fewest bytes on the validation events:
   the compact dictionary, sent once, and the ids. The test events are
   encoded only with that one.
4. Trace: the six events of the fixture through `kute events group`.

The corpus is made up (see README.md). WORK must be outside any git
repository. Nothing is chosen by looking at the test stream.
"""
import argparse
import collections
import concurrent.futures
import json
import os
import pathlib
import platform
import subprocess
import sys
import time

import ui_events as ui

SIZES = (512, 4096)
LIMITS = ("2", "3", "4", "6", "8", "12", "none")
FIXTURE = pathlib.Path("crates/kute-adapters/tests/fixtures/two-builds.jsonl")
REPO = pathlib.Path(__file__).resolve().parents[2]
# What a run took is not expected to repeat.
NOT_COMPARED = {"seconds", "peak_memory_bytes", "train_seconds", "train_peak_memory_bytes"}


def git(folder, *args):
    return subprocess.run(["git", *args], cwd=folder, capture_output=True, text=True, check=True).stdout.strip()


def source(folder):
    return {"commit": git(folder, "rev-parse", "HEAD"), "tree_has_changes": bool(git(folder, "status", "--porcelain"))}


def differences(ours, theirs, where=""):
    if isinstance(ours, dict) and isinstance(theirs, dict):
        out = []
        for key in sorted(ours.keys() | theirs.keys()):
            if key not in NOT_COMPARED:
                out += differences(ours.get(key), theirs.get(key), f"{where}/{key}")
        return out
    return [] if ours == theirs else [{"figure": where, "published": theirs, "now": ours}]


def score(train, truth, found):
    """found: (symbols, count), most used first. The rules of job_name in ui_events.py, for the figures compared here."""
    motifs = {name: list(shapes) for name, shapes in truth["motifs"].items()}
    letter = {}
    chars = lambda symbols: "".join(letter.setdefault(s, chr(0x100 + len(letter))) for s in symbols)
    joined = "\uffff".join(chars([train.symbols[i] for i in g]) for g in train.by_workflow().values())
    planted = collections.Counter()
    for g in train.by_workflow().values():
        shapes = [ui.Format.shape(train.symbols[i]) for i in g]
        for name, motif in motifs.items():
            planted[train.records[g[0]]["thing"], name] += sum(shapes[i:i + len(motif)] == motif for i in range(len(shapes) - len(motif) + 1))
    targets = {pair for pair, n in planted.items() if n >= 5}
    crossing, held, exact, places = 0, set(), set(), []
    for symbols, _ in found:
        if chars(symbols) not in joined:
            crossing += 1
            places.append(False)
            continue
        shapes, thing = [ui.Format.shape(s) for s in symbols], ui.Format.thing(symbols[0])
        held.update((thing, name) for name, motif in motifs.items() if ui.contains(shapes, motif))
        hits = {(thing, name) for name, motif in motifs.items() if shapes == motif} & targets
        exact |= hits
        places.append(bool(hits))
    return {"runs": len(found), "runs_found_in_no_workflow": crossing, "planted_pairs": len(targets), "planted_pairs_found": len(targets & held),
            "planted_pairs_found_exactly": len(targets & exact), "planted_in_first_10": sum(places[:10]), "planted_in_first_100": sum(places[:100])}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--baseline-kute", required=True, help="kute built from the pinned commit")
    parser.add_argument("--baseline-source", required=True, help="the checkout it was built from")
    parser.add_argument("--kute", required=True, help="kute built from this checkout")
    parser.add_argument("--example", required=True, help="the grouped_records example built from this checkout")
    parser.add_argument("--glyphs", required=True)
    parser.add_argument("--work", required=True)
    parser.add_argument("--size", default="small", choices=sorted(ui.MESSAGES))
    parser.add_argument("--report")
    args = parser.parse_args()
    started = time.perf_counter()
    work = pathlib.Path(args.work).resolve()
    if any((d / ".git").exists() for d in (work, *work.parents)):
        raise SystemExit("--work is inside a git repository; choose a folder outside any repository")
    bench, glyphs = ui.Bench(args.baseline_kute, work), pathlib.Path(args.glyphs).resolve()
    published = json.loads((REPO / "examples/ui-events" / f"report-{args.size}-ui-events-branch.json").read_text(encoding="utf-8"))

    # 1. Reproduce.
    corpus_dir = bench.work / "corpus" / args.size
    lock = json.loads((glyphs / "events/corpus.lock.json").read_text(encoding="utf-8"))
    ui.node(glyphs / "events/generate.mjs", "--size", args.size, "--seed", lock["seed"], "--out", corpus_dir)
    splits = {}
    for name in ("train", "validation", "test", "drift"):
        data = (corpus_dir / f"{name}.jsonl").read_bytes()
        splits[name] = {"events": data.count(b"\n"), "bytes": len(data), "sha256": ui.sha(data), "matches_lock": lock["sizes"][args.size][f"{name}.jsonl"]["sha256"] == ui.sha(data)}
    del data
    # The drift stream is checked against its digest and not used.
    corpus = {name: ui.Stream(corpus_dir / f"{name}.jsonl") for name in ("train", "validation", "test")}
    truth = json.loads((corpus_dir / "truth.json").read_text(encoding="utf-8"))
    train = corpus["train"]
    bench.write("train.workflow.ev.jsonl", ui.event_lines([train.symbols[i] for g in train.by_workflow().values() for i in g]))
    vocabs, made = {}, {}
    for size in SIZES:
        name = f"vocab/workflow-{size}.kvf"
        bench.path(name)
        done = bench.run("train", "--input", "train.workflow.ev.jsonl", "--id", "example:ui:events:workflow", "--algorithm", "sequence-bpe", "--adapter", "jsonl-events",
                         "--adapter-option", "field=event", "--vocab-size", size, "--output", name, "--force").json()
        vocabs["workflow", size] = {"file": name}
        made[f"workflow order, {size}"] = {"digest": done["summary"]["digest"], "tokens": done["summary"]["tokens"], "merges": done["summary"]["merges"]}
    naming = {}
    ui.job_name(bench, ui.Format(glyphs), corpus, truth, vocabs, naming)
    # Through JSON, so that both sides have lists where Python has tuples.
    ours = json.loads(json.dumps({"corpus": splits, "vocabularies": made, **naming["name"], "naming_by_vocabulary": naming["name"]["vocabularies"]}))
    ours["vocabularies"] = made
    theirs = {**published["name"], "corpus": published["corpus"],
              "vocabularies": {k: {f: published["vocabularies"][k][f] for f in ("digest", "tokens", "merges")} for k in made},
              "naming_by_vocabulary": {k: published["name"]["vocabularies"][k] for k in made}}
    changed = differences(ours, theirs)

    # 2. Compare.
    def selected(stream, order):
        return b"".join(ui.canon({"session": stream.records[i]["session"], "workflow": stream.records[i]["workflow"], "t": stream.records[i]["t"], "event": stream.symbols[i]}) + b"\n" for i in order)

    for name, s in corpus.items():
        bench.write(f"{name}.grouped.jsonl", selected(s, range(len(s.records))))
    sorted_by_workflow = [i for g in train.by_workflow().values() for i in g]
    bench.write("train.sorted.jsonl", selected(train, sorted_by_workflow))
    neighbours = lambda order: sum(train.records[a]["workflow"] != train.records[b]["workflow"] for a, b in zip(order, order[1:]))
    example = ui.Bench(args.example, work)
    commands = []

    def one(mode, size, limit, source, other):
        """One vocabulary: its report without the use counts, and its table."""
        file = f"vocab/{mode}-{size}-{limit}-{source}.kvf"
        command = [mode, size, limit, f"train.{source}.jsonl", f"{other}.grouped.jsonl", file]
        done = example.run(*command)
        commands.append("grouped_records " + " ".join(map(str, command)))
        result = done.json()
        used = result["encoding"]["train, read by record" if mode == "grouped" else "train, read as one sequence"]["uses"]
        for audit in result["encoding"].values():
            del audit["uses"]
        result["encoding"] = {name.replace("other", other): audit for name, audit in result["encoding"].items()}
        tokens = json.loads(bench.read(file))["tokens"]
        found = sorted(((t["symbols"], used[t["id"]]) for t in tokens if len(t["symbols"]) > 1), key=lambda run: -run[1])
        compact = bench.run("convert", "--input", file, "--output", file + "b", "--force").json()
        return {**result, "naming": score(train, truth, found), "dictionary_bytes": compact["output"]["bytes"],
                "process_seconds": round(done.seconds, 3), "process_peak_memory_bytes": done.peak}, [t["symbols"] for t in tokens]

    runs, both_orders = {}, {}
    for size in SIZES:
        runs[f"whole, {size}"], _ = one("whole", size, "none", "grouped", "test")
        if runs[f"whole, {size}"]["digest"] != made[f"workflow order, {size}"]["digest"]:
            raise SystemExit(f"the library's ungrouped vocabulary of {size} is not the one kute train makes")
        runs[f"grouped, {size}"], table = one("grouped", size, "none", "grouped", "test")
        again, other_table = one("grouped", size, "none", "sorted", "test")
        both_orders[size] = {"same_tokens": table == other_table, "tokens_used_across_a_workflow_edge": {k: v["tokens_used_across_a_workflow_edge"] for k, v in again["encoding"].items() if "by record" in k}}

    # 3. Limit. Several at once, so no times are kept.
    jobs = [(size, limit) for size in SIZES for limit in LIMITS]
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        swept = list(pool.map(lambda job: one("grouped", *job, "grouped", "validation")[0], jobs))
    sweep, chosen = {}, {}
    for (size, limit), run in zip(jobs, swept):
        audit = run["encoding"]["validation, read by record"]
        sweep.setdefault(size, {})[limit] = {
            "learned_runs": run["merges"], "runs_that_are_a_whole_training_workflow": run["runs_that_are_a_whole_training_workflow"],
            "validation_tokens": audit["tokens"], "id_bytes": audit["id_bytes"], "dictionary_bytes": run["dictionary_bytes"],
            "cost": audit["id_bytes"] + run["dictionary_bytes"], "runs_found_in_no_workflow": run["naming"]["runs_found_in_no_workflow"],
            "planted_pairs_found": run["naming"]["planted_pairs_found"], "planted_pairs_found_exactly": run["naming"]["planted_pairs_found_exactly"]}
    for size in SIZES:
        chosen[size] = min(LIMITS, key=lambda limit: (sweep[size][limit]["cost"], LIMITS.index(limit)))
        if chosen[size] != "none":
            runs[f"grouped, {size}, longest {chosen[size]}"], _ = one("grouped", size, chosen[size], "grouped", "test")

    # 4. Trace.
    new = ui.Bench(args.kute, work)
    fixture = (REPO / FIXTURE).read_bytes()
    bench.write("two-builds.jsonl", fixture)
    flags = ["--symbol-field", "event", "--group-field", "session", "--group-field", "workflow", "--sequence-field", "seq", "--sequence-start", "0",
             "--time-field", "ms", "--time-unit", "ms", "--closing-symbol", "ready", "--closing-symbol", "failed"]
    trace = [json.loads(line) for line in new.run("events", "group", "two-builds.jsonl", *flags).out.splitlines()]

    report = {
        "what": "KUT-01 to KUT-03: the published ui-events baseline made again, and the same events read as one record per workflow. Made-up data.",
        "size": args.size, "seed": lock["seed"],
        "baseline": {"source": source(args.baseline_source), "version": bench.run("--version").out.decode().strip(), "binary_sha256": ui.sha(pathlib.Path(bench.kute).read_bytes())},
        "this": {"source": source(REPO), "kute_sha256": ui.sha(pathlib.Path(new.kute).read_bytes()), "example_sha256": ui.sha(pathlib.Path(example.kute).read_bytes())},
        "generator": source(glyphs),
        "compiler": subprocess.run(["rustc", "-vV"], capture_output=True, text=True).stdout.splitlines()[0], "profile": "cargo build --release --locked, no features changed",
        "machine": {"system": platform.platform(), "processor": platform.processor(), "threads": os.cpu_count()},
        "python": sys.version.split()[0], "node": ui.node("--version").strip(),
        "splits": splits,
        "reproduction": {"compared_with": f"report-{args.size}-ui-events-branch.json", "figures_that_differ": changed, "not_compared": sorted(NOT_COMPARED)},
        "reproduced": ours["vocabularies"] | {"discover": {k: v for k, v in ours["discover"].items() if k != "top"}, "plain_counts": {k: {a: b for a, b in v.items() if a != "top"} for k, v in ours["plain_counts"].items() if isinstance(v, dict)}},
        "runs": runs,
        "both_orders": {"what": "grouped training on the same events in the order of the file, which is time, and workflow by workflow", "neighbouring_events_of_two_workflows": {"file": neighbours(range(len(train.records))), "by workflow": neighbours(sorted_by_workflow)}, "sizes": both_orders},
        "limit": {"rule": "fewest bytes on the validation events, the compact dictionary once and every id as a varint; the shorter limit on a tie", "chosen": chosen, "sweep": sweep},
        "fixture": {"file": FIXTURE.as_posix(), "sha256": ui.sha(fixture), "command": "kute events group two-builds.jsonl " + " ".join(flags), "output": trace},
        "commands": commands,
        "missing": {
            "bytes_on_wire": "no container holds one token sequence per workflow yet, so grouped and ungrouped sizes cannot be compared fairly; token counts are given",
            "warm_costs": "every run is a new process, and each was run once",
            "task_metrics": "nothing acts on these tokens yet; naming the planted motifs is the only task",
        },
        "seconds": round(time.perf_counter() - started, 1),
    }
    target = pathlib.Path(args.report) if args.report else work / f"grouped-{args.size}.json"
    target.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(changed)} published figures differ; report: {target.name}")


if __name__ == "__main__":
    main()
