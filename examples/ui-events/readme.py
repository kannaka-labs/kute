"""Writes this example's README from a report of ui_events.py.

    python -X utf8 examples/ui-events/readme.py REPORT.json [--others OTHER-RUNS.json] [--note "TEXT"] > README.md
    python -X utf8 examples/ui-events/readme.py --headlines REPORT.json [REPORT.json ...] > OTHER-RUNS.json

Every figure and every "win" or "loss" below is worked out from the
report: a comparison lands in the wins when KUTE's figure is the better
one and in the losses when it is not. `--headlines` takes the few
figures that carry a verdict out of several reports (other seeds, the
quick size), so that the page can say where a result depends on the
draw or on the size. `--note` adds one sentence to the caveat about
times, for what a report cannot know (how busy the machine was).
"""
import json
import sys

ZSTD_CONTAINER = "KUTE events container (zstd columns)"
RENAMED_CONTAINER = "KUTE events container (zstd columns) on the renamed form"
FIXED = "plain coding, format tables"
BARE = "no frame header"
STANDARD = ("JSON", "CBOR", "MessagePack")
OTHER = "other: a real run inside one workflow that was not planted by name"
FALSE = "false: spans two workflows"


def n(value, digits=0):
    if value is None:
        return "never"
    return f"{value:,.{digits}f}" if digits else f"{round(value):,}"


def pct(a, b):
    """How a compares with b, in words."""
    if a == b:
        return "the same"
    if a >= 3 * b:
        return f"{a / b:,.0f} times as large"
    share = abs(1 - a / b)
    return (f"{share:.1%}" if share < 0.0095 else f"{share:.0%}") + f" {'smaller' if a < b else 'larger'}"


def table(head, rows, right=()):
    lines = ["| " + " | ".join(head) + " |", "|" + "|".join("---:" if i in right else "---" for i in range(len(head))) + "|"]
    lines += ["| " + " | ".join(str(c) for c in row) + " |" for row in rows]
    return "\n".join(lines)


def best(rows, cls, free=None, skip=("KUTE", "split"), only=None, bare=False):
    """The smallest row for a message class. `free`: needs no shared context. `bare`: may have its frame header taken off."""
    found = [row for row in rows.values() if cls in row["mean_bytes"] and not row["method"].startswith(skip) and (free is None or (row["context_bytes"] == 0) == free)
             and (bare or BARE not in row["method"]) and (only is None or row["method"].startswith(only))]
    return min(found, key=lambda row: row["mean_bytes"][cls])


def sweep_counts(row):
    bits = row["one bit changed"]
    return sum(bits.values()), bits.get("accepted, OTHER OUTPUT", 0), bits.get("accepted, output unchanged", 0), bits.get("failed but wrote output", 0)


def crossing(ladder, rival):
    """From how many events on the events container is smaller than a rival, on the rungs of the test stream."""
    rungs = [(s["events"], s["bytes"][ZSTD_CONTAINER] < s["bytes"][rival]) for s in ladder if s["stream"] == "test" and rival in s["bytes"]]
    wins = [e for e, w in rungs if w]
    if not wins:
        return None, rungs[-1][0], None
    first = min(wins)
    steady = all(w for e, w in rungs if e >= first)
    below = max((e for e, w in rungs if e < first), default=None)
    return (first if steady else None), rungs[-1][0], below


def headline(r):
    """The figures of one report that carry a verdict, for the table of other runs."""
    pack, name, predict, stable = r["pack"], r["name"], r["predict"], r["stable"]
    records = {row["method"]: row for row in pack["records"]}
    kev = records[ZSTD_CONTAINER]["mean_bytes"]
    whole = lambda m: records[m]["mean_bytes"]["whole"] if m in records else None
    top = best(records, "whole", free=True)
    standard = best(records, "whole", free=True, only=STANDARD)
    streams = predict["drift_by_prediction"]["streams"]
    flags = lambda s: f"{s['flagged_after']} after, {s['flagged_before']} before"
    refusals = stable["refusals"]
    total, silent, _, _ = sweep_counts(stable["damage_sweep"]["plain token container, every id byte"])
    py = predict["next_event"]["python_tables"]
    return {
        "run": f"{r['size']}, seed {r['seed']}",
        "events in the test stream": pack["events_in_whole"],
        "events container, whole stream, bytes": kev["whole"],
        "JSON + zstd -19": whole("JSON + zstd -19"),
        "MessagePack, renamed + brotli -q 11": whole("MessagePack, renamed + brotli -q 11"),
        "smallest standard format with a general compressor": f"{standard['method']}: {n(standard['mean_bytes']['whole'])}",
        "smallest rival without shared context": f"{top['method']}: {n(top['mean_bytes']['whole'])}",
        "container against the smallest standard format": pct(kev["whole"], standard["mean_bytes"]["whole"]),
        "container against the smallest rival without shared context": pct(kev["whole"], top["mean_bytes"]["whole"]),
        "events container, one event, bytes": kev["1"],
        "test events with a name training lacks": pack["names_not_seen_in_training"]["events_in_whole"],
        "sequence-bpe 512, workflow order: pairs found": f"{name['vocabularies']['workflow order, 512']['planted_pairs_found']} of {name['vocabularies']['workflow order, 512']['planted_pairs']}",
        "sequence-bpe 512, workflow order: runs across workflows": f"{name['vocabularies']['workflow order, 512']['kinds'].get(FALSE, 0)} of {name['vocabularies']['workflow order, 512']['runs']}",
        "kute discover: pairs found": f"{name['discover']['planted_pairs_found']} of {name['discover']['planted_pairs']}",
        "plain count of 2 and 3 event runs: pairs found": f"{name['plain_counts']['every run of 2 or 3 events seen 5 times or more']['planted_pairs_found']} of {name['discover']['planted_pairs']}",
        "next event, kute predict context, top-1": f"{predict['next_event']['kute_predict']['context']['top1_accuracy']:.1%}",
        "next event, Python table of three, top-1": f"{py['table of up to three past events']['top1_accuracy']:.1%}",
        **{f"drift windows flagged: {label}": flags(s) for label, s in streams.items()},
        "timing ratio, drift stream and unchanged stream": f"{predict['drift_in_timing']['drift']['median_ratio_of_medians']} and {predict['drift_in_timing']['control']['median_ratio_of_medians']}",
        "old ids that moved": sum(stable["growth"]["old_ids_that_moved"].values()),
        "chosen bad inputs refused": f"{sum(x['refused'] for x in refusals)} of {len(refusals)}",
        "plain token container, one bit changed in an id byte: decodes to other events": f"{silent} of {total}",
        "exact round trip of all four streams": "yes" if all(v["byte_for_byte"] for v in r["exact_records"].values()) else "NO",
    }


def render(r, others=None, note=""):
    pack, name, predict, stable, exact = r["pack"], r["name"], r["predict"], r["stable"], r["exact_records"]
    classes = list(pack["messages"])
    records = {row["method"]: row for row in pack["records"]}
    symbols = {row["method"]: row for row in pack["symbols_only"]}
    whole_events = pack["events_in_whole"]
    wins, losses, reach = [], [], []

    def judge(better, text):
        (wins if better else losses).append(text)

    def size_table(rows, kute_first):
        order = sorted(rows.values(), key=lambda row: (row["mean_bytes"].get("10", 1e12), row["mean_bytes"].get("whole", 1e12)))
        out = []
        for row in order:
            mark = "**" if row["method"].startswith(kute_first) else ""
            cells = [mark + row["method"] + mark, n(row["context_bytes"]) if row["context_bytes"] else "none"]
            cells += [n(row["mean_bytes"][c], 1 if c != "whole" else 0) if c in row["mean_bytes"] else "" for c in classes]
            even = row.get("break_even_events", {})
            cells.append(n(even["10"]) if "10" in even else "")
            cells.append(f"{row['whole_seconds'] * 1000:,.0f}" if "whole_seconds" in row else "")
            out.append(cells)
        head = ["carried as", "shared context, bytes"] + [f"{c} event{'s' if c != '1' else ''}" if c != "whole" else f"whole stream ({n(whole_events)} events)" for c in classes]
        return table(head + ["events to pay back the context (10-event messages)", "whole stream, ms"], out, right=range(1, len(head) + 2))

    # ---------------------------------------------------------------- job 1 verdicts
    kev = records[ZSTD_CONTAINER]["mean_bytes"]
    renamed = records[RENAMED_CONTAINER]["mean_bytes"]
    json_rivals = [m for m in ("JSON + gzip -9", "JSON + zstd -19", "JSON + brotli -q 11", "JSON + xz -9e") if m in records]
    for rival in json_rivals:
        other = records[rival]["mean_bytes"]["whole"]
        judge(kev["whole"] < other, f"Pack, whole stream, same input bytes: the events container is {n(kev['whole'])} bytes against {n(other)} for {rival} ({pct(kev['whole'], other)}).")
    standard = best(records, "whole", free=True, only=STANDARD)
    judge(kev["whole"] < standard["mean_bytes"]["whole"], f"Pack, whole stream, against JSON, CBOR or MessagePack, plain or renamed, with any of the four general compressors and no shared context: the smallest is {standard['method']} at {n(standard['mean_bytes']['whole'])} bytes; the events container is {n(kev['whole'])} ({pct(kev['whole'], standard['mean_bytes']['whole'])}).")
    top = best(records, "whole", free=True)
    judge(kev["whole"] < top["mean_bytes"]["whole"], f"Pack, whole stream, against any form that needs no shared context: the smallest rival is {top['method']} at {n(top['mean_bytes']['whole'])} bytes, a hand-written coding of about fifty lines that knows the format. The events container on the plain records is {n(kev['whole'])} ({pct(kev['whole'], top['mean_bytes']['whole'])}) and on the renamed records {n(renamed['whole'])} ({pct(renamed['whole'], top['mean_bytes']['whole'])}).")
    shared = best(records, "whole", free=False)
    judge(kev["whole"] < shared["mean_bytes"]["whole"], f"Pack, whole stream, against forms that need shared context: the smallest is {shared['method']} at {n(shared['mean_bytes']['whole'])} bytes with {n(shared['context_bytes'])} bytes held by both sides; the events container is {n(kev['whole'])} ({pct(kev['whole'], shared['mean_bytes']['whole'])}).")
    ladder = pack["ladder"]
    ladder_lines = []
    for rival in ("JSON + gzip -9", "JSON + zstd -19", "JSON + brotli -q 11", "JSON + xz -9e", "MessagePack, renamed + brotli -q 11", "MessagePack, renamed + xz -9e", FIXED + " + brotli -q 11"):
        if rival not in ladder[0]["bytes"]:
            continue
        first, last, below = crossing(ladder, rival)
        if first:
            ladder_lines.append(f"against {rival}: smaller from {n(first)} events" + (f" (larger at {n(below)})" if below else " (the smallest stream tried)"))
        else:
            ladder_lines.append(f"against {rival}: not smaller at any size up to {n(last)} events")
    top_rung = next((step for step in ladder if step["stream"] == "train"), None)
    train_line = ""
    if top_rung:
        mine = top_rung["bytes"][ZSTD_CONTAINER]
        rivals = sorted((v, m) for m, v in top_rung["bytes"].items() if not m.startswith("KUTE"))
        beaten = [f"{m} ({n(v)})" for v, m in rivals if mine < v]
        ahead = [f"{m} ({n(v)})" for v, m in rivals if mine >= v]
        train_line = f" On the training stream ({n(top_rung['events'])} events) the container is {n(mine)} bytes: smaller than {', '.join(beaten) or 'none of the rivals run there'}; larger than {', '.join(ahead) or 'none'}."
    smallest_rung = ladder[0]
    judge(all(smallest_rung["bytes"][ZSTD_CONTAINER] < smallest_rung["bytes"][m] for m in json_rivals), f"Pack, the whole-stream result depends on the size of the stream. The events container {'; '.join(ladder_lines)}. Below those sizes the container's fixed cost decides.")
    for cls in classes[:-1]:
        plain_json = records["JSON"]["mean_bytes"][cls]
        top_small = best(records, cls, free=True)
        judge(kev[cls] < top_small["mean_bytes"][cls], f"Pack, messages of {cls} event{'s' if cls != '1' else ''}: the events container is {n(kev[cls])} bytes a message, against {n(plain_json)} for the JSON it carries and {n(top_small['mean_bytes'][cls], 1)} for the smallest rival without shared context ({top_small['method']}).{' The container has a fixed cost of about ' + n(kev['1'] - plain_json) + ' bytes: a header that lists every column, and a compressed column for each field.' if cls == '1' else ''}")
    short_name = lambda m: m.replace("KUTE tokens, ", "").replace(": ", ", ")
    label_of = lambda cls: f"messages of {cls} event{'s' if cls != '1' else ''}" if cls != "whole" else "the whole stream in time order"
    for cls in classes:
        # A real KUTE file against a real rival: both can be read and checked by the program that made them.
        pool = [m for m in symbols if m.startswith("KUTE") and "ids alone" not in m and cls in symbols[m]["mean_bytes"]]
        mine = min(pool, key=lambda m: symbols[m]["mean_bytes"][cls])
        rival = best(symbols, cls, free=True)
        a, b = symbols[mine]["mean_bytes"][cls], rival["mean_bytes"][cls]
        even = symbols[mine].get("break_even_events", {}).get(cls)
        tail = f" Sending the vocabulary once ({n(symbols[mine]['context_bytes'])} bytes) is paid back after {n(even)} events." if a < b and even else ""
        judge(a < b, f"Symbols only, {label_of(cls)}, a file `kute` can read: the smallest ({short_name(mine)}) is {n(a, int(cls != 'whole'))} bytes against {n(b, int(cls != 'whole'))} for {rival['method']} ({pct(a, b)}).{tail}")
        # The form a stream mode could reach, against rivals with their own frame headers taken off too.
        pool = [m for m in symbols if m.endswith("ids alone") and cls in symbols[m]["mean_bytes"]]
        mine = min(pool, key=lambda m: symbols[m]["mean_bytes"][cls])
        rival = best(symbols, cls, free=True, bare=True)
        a, b = symbols[mine]["mean_bytes"][cls], rival["mean_bytes"][cls]
        even = symbols[mine].get("break_even_events", {}).get(cls)
        reach.append(f"{label_of(cls)[0].upper() + label_of(cls)[1:]}: ids alone ({short_name(mine).replace(', ids alone', '')}) are {n(a, int(cls != 'whole'))} bytes against {n(b, int(cls != 'whole'))} for {rival['method']} ({pct(a, b)})." + (f" The vocabulary ({n(symbols[mine]['context_bytes'])} bytes) would be paid back after {n(even)} events, counted against the smallest rival that keeps its frame." if a < b and even else ""))
    grouped = pack["symbols_only_whole_regrouped_by_workflow"]
    mine = min((k for k in grouped if k.startswith("KUTE") and "ids alone" not in k), key=grouped.get)
    rival = min((k for k in grouped if not k.startswith("KUTE")), key=grouped.get)
    judge(grouped[mine] < grouped[rival], f"Symbols only, whole stream regrouped by workflow, a file `kute` can read: the smallest ({short_name(mine)}) is {n(grouped[mine])} bytes against {n(grouped[rival])} for {rival} ({pct(grouped[mine], grouped[rival])}). The receiver would need the times as well to put the events back in arrival order.")
    one = next(m for m in symbols if m.endswith(": container") and "1" in symbols[m]["mean_bytes"])
    losses.append(f"A token container for one event is {n(symbols[one]['mean_bytes']['1'])} bytes, of which the ids are {n(symbols[one.replace(': container', ': ids alone')]['mean_bytes']['1'])}: every message names its vocabulary by id, version and digest.")
    split = records["split: KUTE token ids alone for the symbols + the other fields"]["mean_bytes"]
    fixed = records["split: fixed 1-byte codes for the symbols + the other fields"]["mean_bytes"]
    judge(split["whole"] < fixed["whole"], f"Whole records with the symbols as tokens and the other fields beside them: {n(split['whole'])} bytes with token ids against {n(fixed['whole'])} with fixed one-byte codes ({pct(split['whole'], fixed['whole'])}). The symbols are a small part of a record; the times and ids are the rest.")
    exact_all = all(v["byte_for_byte"] for v in exact.values())
    trips = pack["events_container_round_trips"]
    judge(exact_all and trips["containers checked"] == trips["containers exact"], f"Exact records: all four streams and {n(trips['containers exact'])} of {n(trips['containers checked'])} test messages came back from the events container byte for byte (the unpacked file compared with the source).")
    odd = r["odd_inputs"]
    odd_bad = [x for x in odd if x["verdict"].startswith(("WRONG", "VALUES"))]
    judge(not odd_bad, f"Untidy inputs to the events container: {len(odd) - len(odd_bad)} of {len(odd)} were handled as the documents say (kept exactly, kept as the same values with the header saying the bytes differ, or refused at pack)." + ("".join(f" Not so: {x['input']} ({x['verdict'].lower()})." for x in odd_bad)))
    unseen = pack["names_not_seen_in_training"]
    if unseen["events_in_whole"]:
        losses.append(f"Names the vocabulary has not seen: {unseen['events_in_whole']} test event{'s' if unseen['events_in_whole'] != 1 else ''} ({', '.join(unseen['symbols'])}) had a name training lacks. In strict mode `kute encode` refuses the message; here it was carried as text with `--unknown escape`. Fixed codes need no such fallback.")

    tr, te = exact["train"], exact["test"]
    ms = lambda m: records[m].get("whole_seconds", 0) * 1000
    losses.append(f"Speed and memory: `kute events pack` took {tr['pack_seconds']} s and {n((tr['pack_peak_memory_bytes'] or 0) / 1e6)} MB for the {n(tr['bytes'] / 1e6, 1)} MB training stream; it holds the whole input in memory. On the test stream, run alone, it took {te['pack_seconds']} s, against {ms('JSON + gzip -9') / 1000:.2f} s for gzip -9 and {ms('JSON + zstd -19') / 1000:.2f} s for zstd -19 in Python. One run each; the `kute` time includes starting the process.")

    # ---------------------------------------------------------------- job 2 verdicts
    def name_row(label, v):
        k = v["kinds"]
        is_motif = k.get("found: is a planted motif", 0)
        return [label, n(v["runs"]), f"{n(is_motif)} ({is_motif / max(v['runs'], 1):.0%})", n(k.get("found: contains a planted motif", 0)), n(k.get(OTHER, 0)), n(k.get(FALSE, 0)),
                f"{v['planted_pairs_found']} of {v['planted_pairs']}", f"{v['planted_pairs_exactly_in_first_n']} of {v['planted_pairs']}", ", ".join(v["motifs_missed"]) or "none"]

    vocab_rows = [name_row(f"sequence-bpe, {label}", v) for label, v in name["vocabularies"].items()]
    d = name["discover"]
    k = d["kinds"]
    vocab_rows.append(name_row("`kute discover`, by workflow", d))
    counts = {label: v for label, v in name["plain_counts"].items() if label != "note"}
    vocab_rows += [name_row(f"plain count, no KUTE: {label}", v) for label, v in counts.items()]
    short_count, same_count = list(counts.values())
    pick = name["vocabularies"]["workflow order, 512"]
    false = pick["kinds"].get(FALSE, 0)
    big = name["vocabularies"]["workflow order, 4096"]
    judge(pick["planted_pairs_found"] >= 0.9 * pick["planted_pairs"], f"Name, vocabulary of 512 trained in workflow order: {pick['planted_pairs_found']} of the {pick['planted_pairs']} planted pairs of thing and motif are inside a learned token; missed motifs: {', '.join(pick['motifs_missed']) or 'none'}.")
    judge(false == 0, f"Name, same vocabulary: {false} of its {pick['runs']} learned runs span two workflows, which is a pattern that does not exist. The share grows with size: {', '.join(str(v['kinds'].get(FALSE, 0)) + ' of ' + str(v['runs']) + ' at ' + l.split(', ')[1] for l, v in name['vocabularies'].items() if l.startswith('workflow'))}.")
    timev = name["vocabularies"]["time order, 512"]
    judge(timev["planted_pairs_found"] >= 0.9 * timev["planted_pairs"], f"Name, vocabulary of 512 trained in time order, as the events arrive: {timev['planted_pairs_found']} of {timev['planted_pairs']} planted pairs found and {timev['kinds'].get(FALSE, 0)} of {timev['runs']} runs span two workflows. Interleaved traffic hides the workflows from the trainer.")
    judge(d["planted_pairs_found"] > same_count["planted_pairs_found"], f"Name, `kute discover` with workflows as records against a plain count of the same number of runs: discover lists {d['planted_pairs_found']} of {d['planted_pairs']} planted pairs among its {n(d['runs'])} runs; the {n(same_count['runs'])} most common runs of 2 to 8 events hold {same_count['planted_pairs_found']}. Discover's list is the better chosen of the two. (It has no runs across workflows, but that is by construction: it reads workflows as separate records.)")
    judge(d["planted_pairs_found"] > short_count["planted_pairs_found"] or (d["planted_pairs_found"] == short_count["planted_pairs_found"] and d["runs"] < short_count["runs"]), f"Name, `kute discover` against the simplest count: every run of 2 or 3 events seen five times or more is {n(short_count['runs'])} runs and holds {short_count['planted_pairs_found']} of {short_count['planted_pairs']} planted pairs, with no KUTE at all; discover needs {n(d['runs'])} runs for {d['planted_pairs_found']}. The planted motifs are 2 or 3 events long, so this corpus is easy for a short count.")
    d_exact = k.get("found: is a planted motif", 0)
    judge(d["planted_pairs_exactly_in_first_n"] >= 0.5 * d["planted_pairs"], f"Name, picking the motifs out: {d_exact} of discover's {n(d['runs'])} runs ({d_exact / max(d['runs'], 1):.0%}) are exactly a planted motif; the rest are longer runs around one, or unnamed. Of the first {d['planted_pairs']} runs it lists, {d['planted_pairs_exactly_in_first_n']} are a planted pair exactly (plain count of short runs: {short_count['planted_pairs_exactly_in_first_n']}; sequence-bpe 512 by use: {pick['planted_pairs_exactly_in_first_n']}). Nothing here ranks the planted motifs first.")
    if d.get("shuffled_control"):
        judge(d["shuffled_control"]["patterns"] < 0.5 * d["runs"], f"Name, `kute discover --control`: on a shuffled copy of the stream it still reports {n(d['shuffled_control']['patterns'])} patterns{' (the limit asked for)' if d['shuffled_control']['patterns'] == 5000 else ''}, against {n(d['runs'])} contiguous ones on the real stream. The control does not tell the real stream from the shuffled one on this corpus; why was not looked into.")

    # ---------------------------------------------------------------- job 3 verdicts
    ne = predict["next_event"]
    kc, kp, kf = ne["kute_predict"]["context"], ne["kute_predict"]["previous"], ne["kute_predict"]["frequency"]
    py = ne["python_tables"]
    judge(kc["top1_accuracy"] > py["first-order table"]["top1_accuracy"], f"Next event on held-out workflows: `kute predict` with up to three past events is right {kc['top1_accuracy']:.1%} of the time, against {py['first-order table']['top1_accuracy']:.1%} for a first-order table and {py['most common event']['top1_accuracy']:.1%} for always saying the most common event.")
    judge(kc["top1_accuracy"] > py["table of up to three past events"]["top1_accuracy"] + 0.002, f"Next event: a plain table of up to three past events, twenty lines of Python, scores {py['table of up to three past events']['top1_accuracy']:.1%} against KUTE's {kc['top1_accuracy']:.1%}. KUTE adds calibrated odds ({kc['bits_per_event']:.2f} bits an event, calibration error {kc['calibration_error']:.3f}) and intervals, not accuracy.")
    streams = predict["drift_by_prediction"]["streams"]
    for label, s in streams.items():
        expected = not label.startswith("timing only")
        ok = s["noticed"] if expected else not s["noticed"] and not s["false_alarm"]
        text = f"Drift by surprise, {label}: windows flagged before the change {s['flagged_before']}, after it {s['flagged_after']}."
        if expected:
            judge(ok, text)
        else:
            losses.append(text + (" The change in timing is not seen: the symbols did not change, and a predictor of symbols cannot see time." if ok else " Something was flagged though no symbol changed: a false alarm."))
    live = predict["drift_by_appearance"]
    live_rows = []
    for label, run in live["runs"].items():
        fs, ka = run["first_seen_in_the_run"], run["kute_appeared"]
        live_rows.append([f"`appeared`, as `kute live` reports it; {label}", ka["before_the_change"], ka["after_the_change"], ka["after_the_change_planted"], "", ka["control"]])
        live_rows.append([f"first seen in the run, worked out by the script; {label}", fs["before_the_change"], fs["after_the_change"], fs["after_the_change_planted"], fs["after_the_change_blocked_then_failed"], fs["control"]])
        judge(fs["after_the_change_blocked_then_failed"] > 0 and fs["before_the_change"] + fs["control"] < fs["after_the_change_planted"],
              f"Drift by new patterns (`kute live`, {label}): after the change {fs['after_the_change']} patterns are seen for the first time, {fs['after_the_change_planted']} of them planted ({fs['after_the_change_blocked_then_failed']} with blocked then failed, the rest on the new things); before it {fs['before_the_change']}, in the unchanged stream {fs['control']}. `kute live`'s own `appeared` list, which compares with the window before only: {ka['after_the_change']} after ({ka['after_the_change_planted']} planted), {ka['before_the_change']} before, {ka['control']} in the unchanged stream.")
    tm = predict["drift_in_timing"]
    judge(tm["noticed"], f"Drift in timing only: recurring runs take {tm['drift']['median_ratio_of_medians']} times as long after the change (middle of {tm['drift']['patterns_compared']} runs; the planted figure is 2 for running steps), {tm['control']['median_ratio_of_medians']} in the unchanged stream. The durations come from `kute discover`; the comparison is this script's.")

    # ---------------------------------------------------------------- job 4 verdicts
    g = stable["growth"]
    judge(not any(g["old_ids_that_moved"].values()) and all(g["old_events_encode_to_the_same_ids"].values()), f"Stable ids: growing from {stable['v1']['tokens']} to {g['v2']['tokens']} tokens ({stable['new_symbols']['new_state']} symbols of a new state, the rest on {len(stable['new_symbols']['new_things'])} new things) and then to {g['v3']['tokens']} moved {sum(g['old_ids_that_moved'].values())} old ids, and old events encode to the same ids under all three.")
    ne4 = stable["new_events"]
    judge(ne4["v1_strict"]["refused"] and ne4["v1_escape"]["decodes_exactly"] and ne4["v2"]["decodes_exactly"] and ne4["v2"]["escaped"] == 0, f"New names: the old vocabulary refuses the changed stream in strict mode, carries it exactly with {ne4['v1_escape']['escaped']} escapes ({n(ne4['v1_escape']['bytes'])} bytes), and the grown one carries it with none ({n(ne4['v2']['bytes'])} bytes).")
    sg = stable["signing"]
    held = {key: (v if isinstance(v, bool) else v["refused"]) for key, v in sg.items() if key != "signature_adds_bytes"}
    checks = list(held.values())
    judge(all(checks), f"Signing: {sum(checks)} of {len(checks)} checks hold (digest unchanged by signing, verifies in both file forms, refused for another key, for no signature, for a signature moved to another vocabulary, and an altered file refused by both `kute verify` and `kute validate`; the throwaway keys were deleted).")
    refused = [x for x in stable["refusals"] if x["refused"]]
    not_refused = [x for x in stable["refusals"] if not x["refused"]]
    wins.append(f"Refusals: {len(refused)} of {len(stable['refusals'])} chosen bad inputs were refused with nothing written: every cut, every added byte, every wrong or missing vocabulary whose honest header was still attached, and every limit that was given.")
    for x in not_refused:
        grew = f" It wrote {n(x['output_bytes'])} bytes from {n(x['input_bytes'])} ({n(x['output_bytes'] / x['input_bytes'])} times the input)." if x.get("output_bytes", 0) > 1000 * x.get("input_bytes", 1) else ""
        other_events = " The output is not the events that were encoded." if x.get("output_is_the_original_events") is False else ""
        losses.append(f"Not refused: `{x['reader']}` took this input and wrote output: {x['input']}.{other_events}{grew}")
    sweep = stable["damage_sweep"]
    sweep_rows = []
    for label, row in sweep.items():
        if label == "message":
            continue
        total, silent, same, partial = sweep_counts(row)
        cuts = row["cut short"]
        sweep_rows.append([label, row["file_bytes"], total, total - silent - same - partial, same, f"**{silent}**" if silent else 0, partial, f"{cuts.get('refused', 0)} of {sum(cuts.values())}"])
        if "header" in label:
            continue
        judge(silent == 0 and partial == 0, f"Damage, {label}: {total} single-bit changes, {silent} decoded to other events without complaint" + (f", {partial} failed but left output" if partial else "") + f"; {cuts.get('refused', 0)} of {sum(cuts.values())} cuts refused." + (" The plain token container has no checksum; `--compress` and the events container do." if silent else ""))
    ar = stable["added_runs"]
    judge(ar["tokens_saved"] >= 0.5 * ar["places_in_the_changed_stream"], f"The {g['v3']['added_runs']} runs added by `kute evolve` in 0.3.0 (blocked then failed, on each thing) made the changed stream {ar['tokens_saved']} token{'' if ar['tokens_saved'] == 1 else 's'} shorter, where it has {ar['places_in_the_changed_stream']} such places. The pair alone encodes to one token ({'checked' if ar['the_pair_alone_is_one_token'] else 'it does NOT'}). The likely cause, not confirmed: in the stream `blocked` has already been taken into an older, longer token by the time the new merge is tried.")

    off = sum(x["held_out_events_wanted"] != x["held_out_events_got"] for x in [ne["kute_run"]] + [v["run"] for v in streams.values()])
    order_change = streams["without the new things"]
    everything = streams["everything that changed"]
    lock_cell = lambda v: "yes" if v["matches_lock"] else ("NO" if v["matches_lock"] is False else "not the locked seed")
    faster = [m for m in json_rivals if kev["whole"] < records[m]["mean_bytes"]["whole"]]
    json_range = sorted(abs(1 - kev["whole"] / records[m]["mean_bytes"]["whole"]) for m in faster)
    json_words = (f"{json_range[0]:.0%} to {json_range[-1]:.0%} smaller than the same JSON with {', '.join(m.split(' + ')[1].split(' ')[0] for m in faster)}" if faster else "not smaller than compressed JSON") + ("" if len(faster) == len(json_rivals) else f" (not smaller than {', '.join(m for m in json_rivals if m not in faster)})")

    gap = kev["whole"] / standard["mean_bytes"]["whole"] - 1
    level = (f"level with the best of JSON, CBOR or MessagePack under a general compressor ({pct(kev['whole'], standard['mean_bytes']['whole'])} than {standard['method']})" if abs(gap) < 0.02
             else f"{pct(kev['whole'], standard['mean_bytes']['whole'])} than the best of JSON, CBOR or MessagePack under a general compressor ({standard['method']})")

    # ---------------------------------------------------------------- other runs
    other_section = ""
    if others:
        keys = [key for key in others[0] if key != "run"]
        mine = f"{r['size']}, seed {r['seed']}"
        cols = sorted(others, key=lambda h: (h["run"] != mine, h["run"].split(",")[0] != r["size"], h["run"]))
        fmt = lambda v: n(v, 1 if isinstance(v, float) and v % 1 else 0) if isinstance(v, (int, float)) else v
        differs = [key for key in keys if len({str(h[key]) for h in cols}) > 1 and not isinstance(cols[0][key], (int, float))]
        sizes = sorted({h["run"].split(",")[0] for h in cols}, key=lambda size: size != r["size"])
        by_size = lambda key: "; ".join(f"{size}, seeds " + "/".join(h["run"].split("seed ")[1] for h in cols if h["run"].startswith(size + ",")) + ": " + " / ".join(str(fmt(h[key])) for h in cols if h["run"].startswith(size + ",")) for size in sizes)
        notes = {
            "container against the smallest standard format": "**Packing and size.** The events container against the best of JSON, CBOR or MessagePack with a general compressor",
            "container against the smallest rival without shared context": "The events container against the best hand-written coding",
            "drift windows flagged: without the new things": "**The order change.** With the new things taken out, what is left is the new order of events and the change in rates. Windows flagged",
            "drift windows flagged: everything that changed": "**Everything that changed.** Windows flagged",
            "drift windows flagged: timing only (also without development, in both halves)": "**Timing only**, where no symbol changed and a flag is a false alarm. Windows flagged",
            "test events with a name training lacks": "**Names training never saw.** A run with any finishes only because the name is carried as text; in strict mode `kute encode` stops. Test events with such a name",
            "plain token container, one bit changed in an id byte: decodes to other events": "**Damage to a plain token container.** One bit changed in an id byte, decoded to other events without complaint",
            "chosen bad inputs refused": "Chosen bad inputs refused",
        }
        moves = [f"* {text} ({by_size(key)})." for key, text in notes.items() if key in cols[0]]
        other_section = f"""
## Other seeds and the quick size

One seed is one draw. The same script was run on {len(cols)} corpora: `--size full`
and `--size small`, each with seeds {', '.join(sorted({h['run'].split('seed ')[1] for h in cols}))}. The first column is the run
this page is written from. The figures are in `other-runs-{r['kute'].replace(' ', '-')}.json`,
made by `readme.py --headlines`.

{table(["measure"] + [h["run"] for h in cols], [[key] + [fmt(h[key]) for h in cols] for key in keys], right=range(1, len(cols) + 1))}

What moves from run to run, read off that table:

{chr(10).join(moves)}

The same in every run: {'; '.join(key for key in keys if key not in differs and not isinstance(cols[0][key], (int, float)))}.
"""

    # ---------------------------------------------------------------- the page
    out = []
    add = out.append
    add(f"""# Interface events

KUTE given four real jobs on a stream of interface events: pack them,
name the patterns that recur, say what comes next and notice when
behaviour changes, and keep a vocabulary stable while it grows. This is
not a pass or fail trial. Each job says what KUTE does well today, where
it loses, and what the next step is. Every baseline is reported, the
ones that beat KUTE included.

    python -X utf8 examples/ui-events/ui_events.py --kute path/to/kute \\
        --glyphs path/to/spacechild-glyphs --work WORK_DIR --size small
    python -X utf8 examples/ui-events/readme.py WORK_DIR/report-small.json

This page itself was made with
`readme.py report-full-kute-0.10.0.json --others other-runs-kute-0.10.0.json --note "..."`.
One script runs everything, from the seed to the tables. `--size small`
is the quick setting (a minute or two; `report-small-kute-0.10.0.json`).
`--size full` is the run this page was written from
(`report-full-kute-0.10.0.json`, {n(r['seconds'])} seconds, {n(r['kute_commands_run'])} `kute` commands);
add `--seed N` for another draw, `--report FILE` to choose where the
report goes. Every figure on this page, and each line under Wins and
Losses, comes from that report through `readme.py`. Python 3.10 or later
and Node 22.18 or later. `zstandard`, `cbor2` and `msgpack` are used
when installed; rows that need a missing one are left out{' (missing in this run: ' + ', '.join(r['not_installed']) + ')' if r['not_installed'] else ''}. Brotli comes
from Node, gzip and xz from Python. `--glyphs` is a checkout of the
Space Child Glyphs repository with its `events/` folder: the event
format and the seeded generator live there. `WORK_DIR` must be outside
any git repository, and the script refuses otherwise: two throwaway
signing keys are made in it, and deleted whether the run ends well or
not.

## The events

An event says that a thing in an interface changed state: the thing is
a sigil such as `sc.sigil.development`, the state is one of nine
(idle, pending, running, paused, blocked, succeeded, failed,
unavailable, unknown), and an action glyph such as `sc.glyph.run` may
have caused it. A record also carries a session, a workflow, a time in
milliseconds and a few optional fields (agent, progress, attempt, queue,
reason). Its **symbol** is the thing, the state and the action in one
name, for example `sc.sigil.development.state.pending.by.run`. The
symbol is not the record: it drops everything else.

**The events are made up.** A seeded generator writes them and writes
down the truth beside them: which of twelve named motifs it planted in
which workflow, and the line at which behaviour changes in the drift
stream. No person and no application was observed.

{table(["stream", "events", "bytes", "sha256 matches the generator's lock file"], [[key, n(v["events"]), n(v["bytes"]), lock_cell(v)] for key, v in r["corpus"].items()], right=(1, 2))}

Seed {r['seed']}, size `{r['size']}`, {r['kute']}. The training stream has {r['symbols']['in_train']} different symbols;
the format allows {r['symbols']['the_format_allows']}.

## Standing caveats

* **Made-up data, and tidy.** Ten fixed workflow patterns with evenly
  drawn waits. Real interface traffic is messier, so the scores for
  naming and predicting flatter every method here, KUTE and baselines
  alike. The planted motifs are two or three events long, which a plain
  count of short runs finds as well as anything.
* **KUTE ids are not a language model's prompt tokens.** Nothing here
  makes a model's input shorter or cheaper.
* **This page is one seed.** {'The section on other seeds and the quick size says which results held on other draws and which did not.' if others else 'Other seeds were not run for this page.'}
  Sizes repeat exactly. Times do not, and every `kute` time includes
  starting a process, which costs far more than the work for a small
  message.{' ' + note if note else ''}
* **Token sizes are for names seen in training.** A name the vocabulary
  lacks is carried as text (`--unknown escape`); in this run {unseen['events_in_whole']} test
  event{'s' if unseen['events_in_whole'] != 1 else ''} needed that. Fixed codes cover all {r['symbols']['the_format_allows']} symbols the format allows.
* **"ids alone" is not a file.** Those rows are a token container with
  its header taken off by the script. No `kute` command writes or reads
  that form, and it has no vocabulary check, no count and no checksum.
  It shows what a stream mode could reach; it is not counted as a win.
* **Settings were not tuned.** Where a command has settings, one was
  chosen before the result was seen and it is named beside the figure.
  In two places (`kute discover --top`, `kute live --max-patterns`) the
  first setting cut its list short and a second was tried; both are
  reported.
* **An earlier result still stands:** on agent messages (`examples/queensync`)
  a general compressor was smaller than KUTE's containers. The first
  table below says where that holds here and where it does not.

## Where KUTE is today, job by job

| job | does well | loses | next step |
|---|---|---|---|
| 1. Pack | whole streams of complete records, exactly, in one file with no setup: {n(kev['whole'])} bytes for {n(whole_events)} events, {json_words}; {level} | a hand-written coding that knows the format, with a general compressor and no shared context, is smaller ({top['method']}: {n(top['mean_bytes']['whole'])}; the container is {pct(kev['whole'], top['mean_bytes']['whole'])}); small messages: {n(kev['1'])} bytes for one event that is {n(records['JSON']['mean_bytes']['1'])} bytes of JSON; short streams | a stream mode (header once, then small frames); time and id columns coded as differences |
| 2. Name | the planted workflows turn up as tokens ({pick['planted_pairs_found']} of {pick['planted_pairs']} pairs at 512, {big['planted_pairs_found']} at 4096); `kute discover` lists {d['planted_pairs_found']} of {d['planted_pairs']}, more than a plain count of as many runs ({same_count['planted_pairs_found']}) | trained tokens run across workflow boundaries ({false} of {pick['runs']} runs at 512, {big['kinds'].get(FALSE, 0)} of {big['runs']} at 4096); discover lists the motifs among {n(d['runs'])} runs and does not rank them first; a count of 2 and 3 event runs finds {short_count['planted_pairs_found']} | one record per workflow in `kute train`; a ranking that puts closed, named patterns first |
| 3. Predict and drift | well calibrated odds on held-out workflows; in this run new names were flagged in {everything['flagged_after']} windows after the change and the new order alone in {order_change['flagged_after']}, with {everything['flagged_before']} before | top-1 equal to a small table, not better; a change in rates alone and a change in timing are not flagged by surprise; the order change needs traffic to show; KUTE gives numbers, the verdict is the script's | a cut by time or by file, and a command that compares two periods |
| 4. Stable vocabulary | ids never move, growth is append-only, signatures hold, {len(refused)} of {len(stable['refusals'])} chosen bad inputs refused; the compressed token container and the events container caught every damaged byte tried | the plain token container has no checksum; the header that names the vocabulary is not protected; `kute decode` has no size limit unless asked; runs added later are mostly unused ({ar['tokens_saved']} of {ar['places_in_the_changed_stream']} places) | a checksum and a default limit; let added runs take part in encoding |

The figures behind each cell follow. The lists of wins and losses at the
end are worked out from the report by `readme.py`, one comparison each.

## Job 1: pack

Input: `test.jsonl`, cut in time order as the events would arrive, into
{', '.join(f"{pack['messages'][c]} messages of {c} event{'s' if c != '1' else ''}" for c in classes[:-1])}, and the whole stream as one message.
Every method gets the same events. Figures are mean bytes per message.

Three things are kept apart on purpose:

* **Renaming.** "Renamed" rows first rewrite each record with fixed
  tables from the format: one-letter keys, ids as numbers, and thing,
  state and action as one number out of {r['symbols']['the_format_allows']}. Nothing is learned; the
  step is exact both ways and was checked on every test event. What a
  renamed row saves over its plain row is the saving from canonical
  names, and has nothing to do with KUTE.
* **Knowing the format.** The "plain coding" and "plain columns" rows
  go one step further than renaming: a flags byte, numbers of variable
  length, and time stored as the difference from the event before. They
  are what a programmer who knows this format would write in an
  afternoon. With "format tables" they use only the format's own fixed
  tables, so they need no shared context; with "tables from training"
  the numbering is learned and counts as context.
* **Shared context.** A method that needs something both sides already
  hold (a trained dictionary, a vocabulary, a learned numbering) has
  that something's size in the second column. "Cold" is the message
  plus that column; "cached" is the message alone. The break-even
  column is how many events it takes, in 10-event messages, for the
  saving over the smallest method that needs nothing to pay for sending
  the context once; "never" means it is not smaller. The fixed tables
  of the format are counted as part of the format, not as context.

### Complete records

{size_table(records, ("KUTE", "split"))}

Settings:

{chr(10).join(f'* **{key}**: {v}' for key, v in pack['settings'].items())}

The events container is the one KUTE artifact here that holds whole
records. "split" rows are not a KUTE feature: the script puts the
symbols in a token container (or in fixed one-byte codes) and the other
fields beside them, to see what tokens would add; the whole-stream split
was rebuilt into the original lines ({'exact' if pack['split_round_trip_exact_on_whole'] else 'NOT exact'}).
Peak memory of `kute events pack` on the whole test stream: {n(pack['peak_memory_bytes'].get('kute events pack, zstd', 0) / 1e6, 1)} MB.
The whole-stream time of a `kute` row is one command run alone; the
small messages were packed eight at a time.

### How the result moves with the size of the stream

The same comparison on the first N events of the test stream{', and on the training stream as one larger rung (the slowest rivals left out there)' if any(s['stream'] == 'train' for s in ladder) else ''}.
Bytes for the whole of each stream:

{table(["carried as"] + [f"{n(s['events'])} events" + (" (train)" if s["stream"] == "train" else "") for s in ladder], [[("**" + m + "**") if m.startswith("KUTE") else m] + [n(s["bytes"][m]) if m in s["bytes"] else "" for s in ladder] for m in sorted(ladder[0]["bytes"], key=lambda m: [s for s in ladder if s["stream"] == "test"][-1]["bytes"][m])], right=range(1, len(ladder) + 1))}

The events container, {'; '.join(ladder_lines)}.{train_line}

### The symbol stream alone

This table is about names only. It is the like-for-like home of a
learned vocabulary, and it is **not** a way to carry records.

{size_table(symbols, ("KUTE",))}

"ids alone" is a token container without its header, which is what
would remain if both sides had agreed the vocabulary some other way. No
`kute` command writes or reads that form: the script subtracts the
header, and with it goes every check of job 4. The fair rivals for it
are the "no frame header" rows, a general compressor with its own
framing taken off in the same way.

What a stream mode could reach, on those terms (not counted as wins):

{chr(10).join('* ' + line for line in reach)}

The same whole stream with each workflow's events put together, which
is the order the "workflow order" vocabularies were trained in (the
receiver would need the times to restore the arrival order):

{table(["carried as", "bytes"], [[("**" + key + "**") if key.startswith("KUTE") else key, n(v)] for key, v in sorted(grouped.items(), key=lambda kv: kv[1])], right=(1,))}

### The vocabularies

{table(["trained in", "size asked", "tokens", "longest token, events", "text file, bytes", "compact file, bytes", "train, s", "peak memory, MB"], [[key.split(" order, ")[0], key.split(", ")[1], n(v["tokens"]), v["longest_token_events"], n(v["kvf_bytes"]), n(v["kvfb_bytes"]), v["train_seconds"], n(v["train_peak_memory_bytes"] / 1e6, 1)] for key, v in r["vocabularies"].items()], right=range(1, 8))}

The compact file is what "shared context" counts for a vocabulary.

### Exact records

The symbolic stream is not the record, so the record has to survive
somewhere. `kute events pack` then `kute events unpack`, and the
unpacked file compared byte for byte with the source:

{table(["stream", "events", "source bytes", "container bytes", "byte for byte", "gzip -9 of the source", "zstd -19 of the source", "pack, s", "peak memory, MB"], [[key, n(v["events"]), n(v["bytes"]), n(v["container_bytes"]), "yes" if v["byte_for_byte"] else "NO", n(v["gzip_9_bytes"]), n(v["zstd_19_bytes"]) if v["zstd_19_bytes"] else "", v["pack_seconds"], n((v["pack_peak_memory_bytes"] or 0) / 1e6, 1)] for key, v in exact.items()], right=range(1, 9))}

The corpus is tidy, so the container was also given inputs that are
not. "Exact" is the unpacked bytes equal to the source; the header's
`byte_exact` flag is shown beside it because the two can disagree:

{table(["input", "result", "header says byte exact", "it says"], [[x["input"], ("**" + x["verdict"] + "**") if x["verdict"].startswith(("WRONG", "VALUES")) else x["verdict"], "" if not x["packed"] else ("yes" if x["header_says_byte_exact"] else "no"), x.get("says", "").replace("kute: ", "").replace("|", "/")[:110]] for x in odd])}

## Job 2: name recurring patterns

The generator planted {len(name['planted']['motifs_present_in_train'])} named motifs in the training stream
({', '.join(f'{key} {n(v)}' for key, v in sorted(name['planted']['motif_counts'].items(), key=lambda kv: -kv[1]) if v)}); the script's own search
{'agrees' if name['planted']['agrees_with_truth_file'] else 'DOES NOT agree'} with the generator's counts. A motif on a thing is a
"planted pair"; {name['planted']['pairs_of_thing_and_motif_seen_5_times_or_more']} pairs occur five times or more. Each learned run of two
or more events is put in one of four kinds:

* **is a planted motif**: exactly a motif's events;
* **contains a planted motif**: a longer run with a motif inside it;
* **other**: a run that really recurs inside single workflows but has
  no planted name (`running, running`, or `running, succeeded`);
* **false**: a run that never occurs inside one workflow. It joins the
  end of one workflow to the start of the next.

A pair counts as **found** when its motif is inside any listed run, so
a long list finds pairs easily; the two columns beside it say how much
of the list is a motif and nothing else, and how many of the first {name['planted']['pairs_of_thing_and_motif_seen_5_times_or_more']}
runs a method lists are a planted pair exactly (its own order: use for
tokens, discover's order, count for the plain rows).

{table(["method", "runs listed", "is a motif (share of runs)", "contains a motif", "other", "false", "planted pairs found", f"planted pairs exactly, in the first {name['planted']['pairs_of_thing_and_motif_seen_5_times_or_more']} listed", "motifs missed"], vocab_rows, right=range(1, 8))}

The plain count rows use no KUTE: {name['plain_counts']['note']}.
`kute discover` reads workflows as separate records, so its zero in the
"false" column is by construction, like the plain count's.

The most used tokens of the 512 vocabulary trained in workflow order:

{table(["thing", "events in the token", "times used", "times in one workflow", "kind"], [[t["thing"], ", ".join(t["shapes"]), n(t["count"]), n(t["inside_one_workflow"]), t["kind"].split(": ")[1] + (" (" + ", ".join(t["motifs"]) + ")" if t["motifs"] else "")] for t in pick["top"][:10]], right=(2, 3))}

"Times used" counts the token when the training stream is encoded;
"times in one workflow" counts the run wherever it occurs, including
inside longer tokens. `kute discover` settings: {d['settings']}.

## Job 3: next event and drift

### Next event

Counts from `train.jsonl`; scored on `test.jsonl`, whose workflows and
sessions are not in training. {n(py['events'])} events, {n(py['first_events'])} of them the first of a
workflow, where the only thing to go on is how common each start is.

{table(["predictor", "top-1 accuracy", "bits per event", "calibration error"], [
    ["Python: always the most common event", f"{py['most common event']['top1_accuracy']:.1%}", f"{py['most common event']['bits_per_event_add_one']:.2f} (add-one)", ""],
    ["Python: first-order table (the event before)", f"{py['first-order table']['top1_accuracy']:.1%}", f"{py['first-order table']['bits_per_event_add_one']:.2f} (add-one)", ""],
    ["Python: table of up to three past events", f"{py['table of up to three past events']['top1_accuracy']:.1%}", "", ""],
    ["`kute predict`: frequency", f"{kf['top1_accuracy']:.1%}", f"{kf['bits_per_event']:.2f}", f"{kf['calibration_error']:.3f}"],
    ["`kute predict`: previous", f"{kp['top1_accuracy']:.1%}", f"{kp['bits_per_event']:.2f}", f"{kp['calibration_error']:.3f}"],
    ["**`kute predict`: context (up to three)**", f"**{kc['top1_accuracy']:.1%}**", f"**{kc['bits_per_event']:.2f}**", f"{kc['calibration_error']:.3f}"],
], right=(1, 2, 3))}

The first-order table is right {py['first-order table']['top1_on_first_events']:.1%} of the time on first events and
{py['first-order table']['top1_on_later_events']:.1%} on later ones. Bits from the Python tables use add-one
smoothing and are not comparable with KUTE's, which is smoothed
another way; top-1 is the like-for-like column. `kute predict` cannot be
given a held-out file, so the two streams were joined with the test
times moved after the training times and the cut asked for by share of
events; it held out {n(ne['kute_run']['held_out_events_got'])} events where {n(ne['kute_run']['held_out_events_wanted'])} were wanted.
The run took {ne['kute_run']['seconds']} s and {n((ne['kute_run']['peak_memory_bytes'] or 0) / 1e6, 1)} MB.

### Drift

The drift stream changes at line {n(predict['change']['line'])} in four planted ways:

{chr(10).join('* ' + c for c in predict['change']['kinds'])}

**By surprise.** `kute predict` prints its scores over the held-out
time in windows. The rule was fixed first: {predict['drift_by_prediction']['rule'].split(': ', 1)[1]}.
The control is the unchanged test stream. KUTE prints the numbers; the
rule and the verdict are this script's.

{table(["stream", "threshold, bits", "context bits per window (b before, a after, x across the change)", "flagged before", "flagged after", "noticed"], [[label, s["threshold_bits"], " ".join(f"{dict(before='b', after='a', across='x')[w['side']]}{w['context_bits']:.2f}{'!' if w['flagged'] else ''}" for w in s["windows"]), s["flagged_before"], s["flagged_after"], "yes" if s["noticed"] else ("false alarm" if s["false_alarm"] else "no")] for label, s in streams.items()], right=(1,))}

A `!` marks a flagged window. The later rows take planted changes away
one at a time (using the generator's labels) to see which one is being
noticed. The last row keeps only the change in timing, which symbols
cannot show. These verdicts are for this stream of {n(r['corpus']['drift']['events'])} events{'; the section on other seeds and the quick size shows how they move' if others else ''}.

**By new patterns.** `kute live` reports, for each window of time, the
patterns found and which of them were not in the window before.
Settings: {live['settings']}.

{table(["", "before the change", "after the change", "of those, planted", "of those, blocked then failed", "unchanged stream"], live_rows, right=(1, 2, 3, 4, 5))}

Planted means a pattern on one of the new things or one with blocked
followed by failed. Settings tried: {live['settings_tried']}.
{live['note'][0].upper() + live['note'][1:]}.

**In timing.** {tm['what'][0].upper() + tm['what'][1:]}.
Rule: {tm['rule'].split(': ', 1)[1]}.

{table(["", "runs compared", "middle ratio", "share at 1.5 or more"], [["drift stream, after over before", tm["drift"]["patterns_compared"], tm["drift"]["median_ratio_of_medians"], tm["drift"]["share_with_ratio_1.5_or_more"]], ["unchanged stream, second half over first", tm["control"]["patterns_compared"], tm["control"]["median_ratio_of_medians"], tm["control"]["share_with_ratio_1.5_or_more"]]], right=(1, 2, 3))}

Noticed: {'yes' if tm['noticed'] else 'no'}. How: {tm['how']}.

## Job 4: a stable vocabulary

Version 0.1.0 ({stable['v1']['tokens']} tokens) was trained on the training symbols with
every workflow that reaches the state `{stable['held_out_state']}` left out, so that a
state it has never seen can arrive later, along with the two new things
of the drift stream. "Old events" below are the {n(stable['old_events']['events'])} test events of
workflows made only of names 0.1.0 knows.

| step | result |
|---|---|
| `kute validate` 0.1.0 | {stable['validate']['passed']} of {stable['validate']['vectors']} embedded test vectors pass, {stable['validate']['failures']} failures |
| digest | `{stable['v1']['digest']}` |
| `kute convert` to the compact form and back | {n(stable['validate']['compact_form_bytes'])} bytes against {n(stable['v1']['file_bytes'])} as text; same digest: {'yes' if stable['validate']['compact_form_same_digest'] else 'NO'}; text form again byte for byte: {'yes' if stable['validate']['text_form_again_same_bytes'] else 'NO'} |
| `kute evolve` to 0.2.0 | {g['v2']['added']} symbols added ({stable['new_symbols']['new_state']} of the new state, the rest on {', '.join(t.split('.')[-1] for t in stable['new_symbols']['new_things'])}); {g['v2']['tokens']} tokens; parent recorded: {'yes' if g['v2']['parent'] == stable['v1']['digest'] else 'NO'} |
| `kute evolve` to 0.3.0 | {g['v3']['added_runs']} runs added (blocked then failed, on each thing seen before); {g['v3']['tokens']} tokens |
| old ids that moved | {g['old_ids_that_moved']['2']} in 0.2.0, {g['old_ids_that_moved']['3']} in 0.3.0; `kute compare`: {g['kute_compare_v1_v3']['shared_with_same_id']} of {g['kute_compare_v1_v3']['a_tokens']} shared with the same id |
| old events under each version | {', '.join(f"{n(v)} tokens under 0.{key}.0" for key, v in g['old_events_tokens'].items())}; same ids: {'yes' if all(g['old_events_encode_to_the_same_ids'].values()) else 'NO'} |
| changed stream, 0.1.0, strict | {'refused' if ne4['v1_strict']['refused'] else 'NOT refused'}: "{ne4['v1_strict']['says'].replace('kute: ', '')}" |
| changed stream, 0.1.0, `--unknown escape` | {n(ne4['v1_escape']['tokens'])} tokens, {n(ne4['v1_escape']['bytes'])} bytes, {ne4['v1_escape']['escaped']} escaped, decodes exactly: {'yes' if ne4['v1_escape']['decodes_exactly'] else 'NO'} |
| changed stream, 0.2.0, strict | {n(ne4['v2']['tokens'])} tokens, {n(ne4['v2']['bytes'])} bytes, {ne4['v2']['escaped']} escaped, decodes exactly: {'yes' if ne4['v2']['decodes_exactly'] else 'NO'} |
| changed stream, 0.3.0, strict | {n(ne4['v3']['tokens'])} tokens, {n(ne4['v3']['bytes'])} bytes |
| a new agent | changes nothing: the agent is not part of the symbol, so `a31` to `a35` grow no vocabulary |

Signing, with two keys made in the work folder and deleted afterwards:

{table(["check", "holds"], [[key.replace("_", " "), "yes" if v else "NO"] for key, v in held.items()])}

A signature adds {sg['signature_adds_bytes']} bytes to the text file.

What the readers refuse. "Refused" means a non-zero exit and no output
file. These are chosen cases, each one deterministic:

{table(["reader", "input", "refused", "it says, or what it wrote"], [[f"`{x['reader']}`", x["input"], "yes" if x["refused"] else "**NO**", x["says"].replace("kute: ", "").replace("|", "/")[:150] or (f"wrote {n(x['output_bytes'])} bytes" + (", not the events that were encoded" if x.get("output_is_the_original_events") is False else "") if x.get("output_bytes") else "")] for x in stable["refusals"]])}

Three of these deserve a plain sentence each. The header of a token
container is readable text that names the vocabulary by id, version and
digest; nothing signs or checks it, so a container whose header is
rewritten to name the reader's vocabulary decodes under that vocabulary
to other events. `kute decode` has no size limit unless `--max-units`
is given, so a few hundred bytes can ask for any amount of output
(`kute events unpack` has a default limit of 4 GiB). And a plain token
container has no checksum.

Damage, swept instead of hand-picked: {sweep['message']}.

{table(["container and bytes tried", "file bytes", "single-bit changes", "refused", "accepted, same output", "accepted, OTHER events", "failed but left output", "cuts refused"], sweep_rows, right=range(1, 8))}

For anything stored or sent, `kute encode --compress` or the events
container is the form to use until the plain container has a checksum.
A changed header byte that is accepted with the same output sits in a
field the decoder does not use.

Would the grown vocabulary earn its place? `kute shadow` on {stable['shadow']['inputs']}:

{table(["candidate", "decision", "parent bytes", "candidate bytes", "escapes, parent", "escapes, candidate", "candidate file", "break-even horizon"], [[key, v.get("decision", v.get("error", "")), n(v.get("parent_bytes", 0)), n(v.get("candidate_bytes", 0)), v.get("parent_escaped", ""), v.get("candidate_escaped", ""), n(v.get("candidate_file_bytes", 0)), n(v.get("break_even_horizon"), 2) if v.get("break_even_horizon") else ""] for key, v in stable["shadow"].items() if key != "inputs"], right=range(2, 8))}

The decision is information, not a gate. The parent carries each unseen
name as an escape, every time; the candidate pays once, for its file.
The horizon is how many times this much traffic the file has to pay for.
{other_section}
## What KUTE could not do, or did badly

Each is a candidate issue. Where the script did something else instead,
it says what.

1. **No small-message mode.** Every token container names its
   vocabulary in a JSON header of about {n(symbols[one]['mean_bytes']['1'] - 1)} bytes, and an events container
   for one event is {n(kev['1'])} bytes. Interface traffic is small messages. There
   is no way to send the header once and frames after it. The "ids
   alone" rows subtract the header in the script. A real stream mode
   would need what the header gives today in a few bytes a frame: a
   short tag of the vocabulary digest, a count and a checksum.
2. **The events container does not code times and ids as
   differences, and uses no knowledge of the names.** A hand-written
   coding that stores each time as the difference from the one before
   is {pct(top['mean_bytes']['whole'], kev['whole'])} than the container on the whole stream, with no shared
   context. This is the largest packing gap found.
3. **`kute train` has no group field.** With the `jsonl-events` adapter
   a file is one record, so `sequence-bpe` merges across the end of one
   workflow and the start of the next. Regrouping the file by workflow
   (done here) does not stop it. `kute discover --group-field` reads
   workflows as records; `kute train` cannot.
4. **The events container uses no vocabulary, and tokens carry only
   names.** No single KUTE file holds exact records and uses what was
   learned. The "split" rows glue the two together outside KUTE.
5. **`kute events pack` wants the event name as one string field.** It
   cannot build the symbol from thing, state and action, and it refuses
   a number as the name, so the renamed form was packed with its code
   written as text.
6. **`kute discover` lists, it does not rank.** The planted motifs are
   in its list, among many longer runs that contain them. There is no
   option that puts short, closed patterns first.
7. **`kute predict` cuts by share of events only.** There is no cut
   time and no held-out file. The sealed split was approximated by
   joining the files; the cut was {'exact in every run here' if not off else f'one event off in {off} of the {len(streams) + 1} runs here'}.
8. **Nothing gives a drift verdict.** `kute predict` prints windows and
   `kute live` prints what appeared; the threshold, the control and the
   yes or no are this script's. `kute live` compares a window with the
   one before only, so after a quiet window everything "appears".
9. **Timing has no comparison.** `kute discover` reports how long a
   pattern takes in one input. Comparing two periods is done here by
   reading two reports. `kute signals` is a container for numbers, not a
   detector.
10. **The plain token container has no checksum, and its header is not
    protected.** A changed id that is still a valid id decodes to other
    events, and a rewritten header makes another vocabulary's ids
    acceptable (see the refusal and damage tables). The compressed
    container catches a damaged body; its header is as open.
11. **`kute decode` has no default size limit.** `--max-units` must be
    given by the caller. This script now gives it on every decode.
    `kute events unpack` defaults to 4 GiB, which is more than many
    disks have free.
12. **`byte_exact` can be wrong.** For a source with an empty line
    between records the events container's header says the bytes are
    exact, and they are not: the empty line is dropped. The pack
    report's source and canonical byte counts differ, and that is the
    reliable check; so is comparing the files, which is what this
    script reports.
13. **`kute shadow` and `kute decode` with `jsonl-events` give back the
    event field only.** A file with other fields beside the event "does
    not decode to itself", and shadow then says the parent "cannot carry
    the inputs". `docs/shadow.md` does not say that inputs must hold the
    one field. Inputs here were written with the event field alone.
14. **Runs added with `kute evolve` are not used where they occur**
    ({ar['tokens_saved']} of {ar['places_in_the_changed_stream']} places), though the pair alone encodes to one token.
15. **One process per message.** A small message costs a process start.
    `kute serve` and `kute mcp` can encode many without that; they were
    not used here.

Every option used was checked against the installed program's `--help`
first. None differed from what the documents describe.

## Wins

{chr(10).join('* ' + w for w in wins)}

## Losses

{chr(10).join('* ' + l for l in losses)}

## Next steps

1. **A stream mode for containers**: the header once, then frames of a
   few bytes, each with a short vocabulary tag, a count and a checksum.
   On the figures above this is the difference between losing and
   competing on small messages.
2. **Differences in the events container's time and id columns**, and
   a column of learned names. The hand-written coding shows the room:
   {n(top['mean_bytes']['whole'])} bytes against {n(kev['whole'])}. Measure each change by itself.
3. **Records in `kute train`**: a group field, so that a token cannot
   join two workflows. Then score this job again.
4. **A ranking in `kute discover`** that puts closed patterns first,
   scored as here: planted pairs exactly among the first listed.
5. **A cut by time or by file in `kute predict`, and a command that
   compares two periods** and says whether order, names, rates or
   timing changed, with the control built in.
6. **A checksum in the plain token container, a protected header, and
   a default limit in `kute decode`.**
7. **Fix `byte_exact`** for sources with empty lines.
8. **A symbol made from several fields** in `kute events pack` and the
   `jsonl-events` adapter.
9. **Messier data.** Everything here is generated. The next corpus
   should have noise, missing events, clock skew and motifs longer than
   three events planted on purpose, still with the truth written down,
   before any real traffic is used.

## Not done

* No real interface traffic, by design.
* Zstandard dictionary size and window lengths were not tuned. Where a
  second setting was tried, both are named. bzip2 was not run.
* Latency of a single message through a long-running `kute serve` was
  not measured.
* The damage sweep changes one bit in each byte tried, not every bit,
  and samples the events container; it is a sample, not a proof.
* Only the event symbol was tokenized. Whether the agent belongs in
  the symbol is an open question for the event format.
""")
    return "\n".join(out)


def main(argv):
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    load = lambda path: json.load(open(path, encoding="utf-8"))
    if argv and argv[0] == "--headlines":
        json.dump([headline(load(path)) for path in argv[1:]], sys.stdout, indent=1, ensure_ascii=False)
        sys.stdout.write("\n")
        return
    others = load(argv[argv.index("--others") + 1]) if "--others" in argv else None
    note = argv[argv.index("--note") + 1] if "--note" in argv else ""
    sys.stdout.write(render(load(argv[0]), others, note))


if __name__ == "__main__":
    main(sys.argv[1:])
