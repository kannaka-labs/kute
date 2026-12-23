"""KUTE on interface events: four jobs, every baseline reported.

    python -X utf8 examples/ui-events/ui_events.py --kute KUTE --glyphs GLYPHS_REPO --work WORK [--size small|full] [--seed N]

GLYPHS_REPO is a checkout of the Space Child Glyphs repository that has
the `events/` folder (the event format and the seeded generator). WORK is
a folder for the corpus and everything made on the way. It must be
outside any git repository (the script refuses otherwise), because two
throwaway signing keys are written there; they are deleted whether the
run ends well or not.

The events are MADE UP by a seeded generator that also writes down the
truth: which workflows it planted and where behaviour changes. Nobody's
activity is in it. The jobs:

  1. pack:      sizes against JSON, CBOR, MessagePack, three hand-written
                codings, gzip, Brotli, Zstandard and xz, before and after
                the same renaming step, for messages of 1, 10 and 100
                events, the whole stream, and a ladder of stream sizes;
                the events container, and the events stream in frames
                of the same sizes;
  2. name:      which runs of events became tokens, scored against the
                planted workflows;
  3. predict:   next event against simple tables, and whether the planted
                change is noticed;
  4. stable:    ids that do not move when the vocabulary grows, signing,
                and what the decoders refuse.

`--size small` takes one to two minutes, `--size full` six to fifteen,
depending on how busy the machine is.
Python 3.10 or later and Node 22.18 or later. `zstandard`, `cbor2` and
`msgpack` are used when installed; rows that need a missing one are left
out and listed. Sizes repeat exactly; times do not.
"""
import argparse
import collections
import gzip
import hashlib
import json
import lzma
import math
import os
import pathlib
import shutil
import statistics
import subprocess
import sys
import time
import zlib
from concurrent.futures import ThreadPoolExecutor

MISSING = []
try:
    import zstandard
except ImportError:
    zstandard = None
    MISSING.append("zstandard")
try:
    import cbor2
except ImportError:
    cbor2 = None
    MISSING.append("cbor2")
try:
    import msgpack
except ImportError:
    msgpack = None
    MISSING.append("msgpack")

HERE = pathlib.Path(__file__).resolve().parent
VOCAB_SIZES = (160, 256, 512, 1024, 4096)
SMALL_MESSAGE_VOCABS = (256, 1024)
SPLIT_VOCAB = 1024
STABLE_VOCAB = 512
ZDICT_BYTES = 16384
BOMB_TOKENS = 50_000
MESSAGES = {"small": {1: 20, 10: 20, 100: 6}, "full": {1: 100, 10: 100, 100: 50}}
LADDER = (100, 300, 1000, 3000, 10000)
OLD_CONTAINER = "KUTE events container (zstd columns, --old-format: what KUTE 0.10 wrote)"
STREAM = "KUTE events stream, one frame a message (a frame needs every frame before it)"
KEYS = {"session": "s", "workflow": "w", "t": "t", "agent": "a", "progress": "p", "attempt": "n", "queue": "q", "reason": "r"}


def canon(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def varint(n):
    out = bytearray()
    while True:
        if n < 0x80:
            out.append(n)
            return bytes(out)
        out.append(n & 0x7F | 0x80)
        n >>= 7


def read_varint(data, at):
    n = shift = 0
    while True:
        byte = data[at]
        at += 1
        n |= (byte & 0x7F) << shift
        if byte < 0x80:
            return n, at
        shift += 7


def peak_memory(process):
    """Peak working set of a finished child, where the system gives it cheaply."""
    if os.name != "nt":
        return None
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in ("peak", "now", "a", "b", "c", "d", "e", "f")]

    counters = Counters()
    counters.cb = ctypes.sizeof(counters)
    call = ctypes.windll.psapi.GetProcessMemoryInfo
    call.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    return counters.peak if call(int(process._handle), ctypes.byref(counters), counters.cb) else None


class Done:
    def __init__(self, code, out, err, seconds, peak):
        self.code, self.out, self.err, self.seconds, self.peak = code, out, err, seconds, peak

    def json(self):
        return json.loads(self.out)

    def said(self):
        text = self.err.decode(errors="replace").strip().splitlines()
        return text[0][:240] if text else ""


class Bench:
    def __init__(self, kute, work):
        self.kute = str(pathlib.Path(kute).resolve())
        self.work = pathlib.Path(work).resolve()
        self.work.mkdir(parents=True, exist_ok=True)
        self.spawns = 0

    def run(self, *args, check=True):
        """One kute command, from the work folder, so that no message names a path outside it."""
        start = time.perf_counter()
        process = subprocess.Popen([self.kute, *map(str, args)], cwd=self.work, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        out, err = process.communicate()
        done = Done(process.returncode, out, err, time.perf_counter() - start, peak_memory(process))
        self.spawns += 1
        if check and done.code != 0:
            raise SystemExit(f"kute {' '.join(map(str, args))[:300]} failed: {err.decode(errors='replace')[:800]}")
        return done

    def path(self, name):
        path = self.work / name
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def write(self, name, data):
        self.path(name).write_bytes(data)
        return name

    def size(self, name):
        return (self.work / name).stat().st_size

    def read(self, name):
        return (self.work / name).read_bytes()


def node(*args, cwd=None):
    done = subprocess.run(["node", *map(str, args)], cwd=cwd, capture_output=True)
    if done.returncode != 0:
        raise SystemExit(f"node {' '.join(map(str, args))[:200]} failed: {done.stderr.decode(errors='replace')[:800]}")
    return done.stdout.decode()


# ---------------------------------------------------------------- the format

class Format:
    """The parts of the event format this script needs, read from the glyph sources."""

    def __init__(self, glyphs):
        tables = json.loads(node("-e", "import('./events/format.mjs').then(m=>console.log(JSON.stringify({THINGS:m.THINGS,STATES:m.STATES,REASONS:m.REASONS,ACT_STATES:m.ACT_STATES})))", cwd=glyphs))
        self.things, self.states, self.reasons = tables["THINGS"], tables["STATES"], tables["REASONS"]
        self.shapes = list(self.states) + [f"{state}.by.{act.split('.')[-1]}" for act, states in sorted(tables["ACT_STATES"].items()) for state in states]
        self.acts = {act.split(".")[-1]: act for act in tables["ACT_STATES"]}
        # Every symbol the format allows, in a fixed order. Nothing here is learned from events.
        self.table = [f"{thing}.state.{shape}" for thing in self.things for shape in self.shapes]
        self.code = {symbol: i for i, symbol in enumerate(self.table)}

    @staticmethod
    def symbol(r):
        return f"{r['thing']}.state.{r['state']}" + (f".by.{r['act'].split('.')[-1]}" if "act" in r else "")

    @staticmethod
    def shape(symbol):
        return symbol[symbol.index(".state.") + 7:]

    @staticmethod
    def thing(symbol):
        return symbol[:symbol.index(".state.")]

    def from_symbol(self, symbol):
        shape = self.shape(symbol)
        state, _, by = shape.partition(".by.")
        return {"thing": self.thing(symbol), "state": state, **({"act": self.acts[by]} if by else {})}

    @staticmethod
    def rest(r):
        return {k: v for k, v in r.items() if k not in ("thing", "state", "act")}

    def short(self, r):
        """The renaming step: fixed tables from the format, short keys, ids as numbers. Exact both ways."""
        out = {"e": self.code[self.symbol(r)], "s": int(r["session"][1:]), "w": int(r["workflow"][1:]), "t": r["t"]}
        if "agent" in r:
            out["a"] = int(r["agent"][1:])
        if "progress" in r:
            out["p"] = round(r["progress"] * 100)
        if "attempt" in r:
            out["n"] = r["attempt"]
        if "queue" in r:
            out["q"] = r["queue"]
        if "reason" in r:
            out["r"] = self.reasons.index(r["reason"])
        return out

    def long(self, s):
        out = {**self.from_symbol(self.table[s["e"]]), "session": f"s{s['s']:06d}", "workflow": f"w{s['w']:07d}", "t": s["t"]}
        if "a" in s:
            out["agent"] = f"a{s['a']:02d}"
        if "p" in s:
            out["progress"] = s["p"] // 100 if s["p"] % 100 == 0 else s["p"] / 100
        if "n" in s:
            out["attempt"] = s["n"]
        if "q" in s:
            out["queue"] = s["q"]
        if "r" in s:
            out["reason"] = self.reasons[s["r"]]
        return out


class Stream:
    def __init__(self, path):
        self.data = path.read_bytes()
        self.lines = self.data.split(b"\n")[:-1]
        self.records = [json.loads(line) for line in self.lines]
        self.symbols = [Format.symbol(r) for r in self.records]

    def by_workflow(self):
        """Workflows in order of their first event, each a list of event indexes."""
        groups = {}
        for i, r in enumerate(self.records):
            groups.setdefault(r["workflow"], []).append(i)
        return groups


def event_lines(symbols):
    return b"".join(canon({"event": s}) + b"\n" for s in symbols)


def timed_lines(stream, indexes=None, shift=0):
    indexes = range(len(stream.records)) if indexes is None else indexes
    return b"".join(canon({"event": stream.symbols[i], "t": stream.records[i]["t"] + shift, "workflow": stream.records[i]["workflow"]}) + b"\n" for i in indexes)


# ---------------------------------------------------------------- a plain dictionary coding

class PlainCoding:
    """The rival a programmer would write in an afternoon: symbols and agents as numbers from a table, a flags
    byte, the rest as variable-length numbers, time as the difference from the event before. Exact both ways;
    a name the table lacks is carried as text. `context_bytes` is what both sides must already hold."""

    def __init__(self, fmt, symbols, agents, context_bytes):
        self.fmt, self.symbols, self.agents, self.bytes = fmt, symbols, agents, context_bytes
        self.symbol_id = {s: i + 1 for i, s in enumerate(symbols)}
        self.agent_id = {a: i + 1 for i, a in enumerate(agents)}

    @classmethod
    def trained(cls, fmt, train):
        """Tables numbered by how common each name was in training: the tables are shared context."""
        symbols = [s for s, _ in collections.Counter(train.symbols).most_common()]
        agents = [a for a, _ in collections.Counter(r["agent"] for r in train.records if "agent" in r).most_common()]
        return cls(fmt, symbols, agents, len(canon({"agents": agents, "symbols": symbols})))

    @classmethod
    def fixed(cls, fmt):
        """Tables from the format alone, as the renaming step uses: nothing learned, nothing to share."""
        return cls(fmt, list(fmt.table), [f"a{i:02d}" for i in range(100)], 0)

    @staticmethod
    def _name(table, name):
        if name in table:
            return varint(table[name])
        raw = name.encode()
        return b"\0" + varint(len(raw)) + raw

    def encode(self, records):
        out, last = bytearray(), 0
        for r in records:
            flags = sum(bit << i for i, bit in enumerate(k in r for k in ("agent", "progress", "attempt", "queue", "reason")))
            out += self._name(self.symbol_id, Format.symbol(r)) + bytes([flags]) + varint(int(r["session"][1:])) + varint(int(r["workflow"][1:])) + varint(r["t"] - last)
            last = r["t"]
            if "agent" in r:
                out += self._name(self.agent_id, r["agent"])
            if "progress" in r:
                out.append(round(r["progress"] * 100))
            for key in ("attempt", "queue"):
                if key in r:
                    out += varint(r[key])
            if "reason" in r:
                out.append(self.fmt.reasons.index(r["reason"]))
        return bytes(out)

    def decode(self, data):
        def name(table, at):
            n, at = read_varint(data, at)
            if n:
                return table[n - 1], at
            length, at = read_varint(data, at)
            return data[at:at + length].decode(), at + length

        records, at, last = [], 0, 0
        while at < len(data):
            symbol, at = name(self.symbols, at)
            flags = data[at]
            session, at = read_varint(data, at + 1)
            workflow, at = read_varint(data, at)
            delta, at = read_varint(data, at)
            last += delta
            r = {**self.fmt.from_symbol(symbol), "session": f"s{session:06d}", "workflow": f"w{workflow:07d}", "t": last}
            if flags & 1:
                r["agent"], at = name(self.agents, at)
            if flags & 2:
                r["progress"] = data[at] // 100 if data[at] % 100 == 0 else data[at] / 100
                at += 1
            for bit, key in ((4, "attempt"), (8, "queue")):
                if flags & bit:
                    r[key], at = read_varint(data, at)
            if flags & 16:
                r["reason"] = self.fmt.reasons[data[at]]
                at += 1
            records.append(r)
        return records


class PlainColumns:
    """The same numbers as PlainCoding.fixed, one column per field, each column compressed by itself when that
    is smaller. Format tables only, so no shared context. A small hand-written column store: the nearest plain
    rival to the events container. Exact both ways."""

    ORDER = ("e", "f", "s", "w", "t", "a", "p", "n", "q", "r")
    WIDE = ("s", "w", "t", "n", "q")

    def __init__(self, fmt, pack, unpack):
        self.fmt, self.pack, self.unpack = fmt, pack, unpack

    def encode(self, records):
        cols, last = {k: bytearray() for k in self.ORDER}, 0
        for r in records:
            s = self.fmt.short(r)
            cols["e"].append(s["e"])
            cols["f"].append(sum(bit << i for i, bit in enumerate(k in s for k in "apnqr")))
            cols["s"] += varint(s["s"])
            cols["w"] += varint(s["w"])
            cols["t"] += varint(s["t"] - last)
            last = s["t"]
            for k in "apr":
                if k in s:
                    cols[k].append(s[k])
            for k in "nq":
                if k in s:
                    cols[k] += varint(s[k])
        out = bytearray()
        for k in self.ORDER:
            raw = bytes(cols[k])
            packed = self.pack(raw)
            best = packed if len(packed) < len(raw) else raw
            out += varint(len(best) << 1 | (best is packed)) + best
        return bytes(out)

    def decode(self, data):
        cols, at = {}, 0
        for k in self.ORDER:
            head, at = read_varint(data, at)
            body = data[at:at + (head >> 1)]
            at += head >> 1
            cols[k] = self.unpack(body) if head & 1 else body
        where = dict.fromkeys(self.ORDER, 0)

        def take(k):
            if k in self.WIDE:
                value, where[k] = read_varint(cols[k], where[k])
            else:
                value, where[k] = cols[k][where[k]], where[k] + 1
            return value

        records, last = [], 0
        for i, flags in enumerate(cols["f"]):
            last += take("t")
            s = {"e": cols["e"][i], "s": take("s"), "w": take("w"), "t": last}
            for bit, k in enumerate("apnqr"):
                if flags >> bit & 1:
                    s[k] = take(k)
            records.append(self.fmt.long(s))
        return records


def xz(data):
    """xz -9e. The dictionary is no larger than the input needs: the same bytes out, without setting up 64 MiB for a short message."""
    size = max(4096, 1 << (len(data) - 1).bit_length()) if data else 4096
    return lzma.compress(data, format=lzma.FORMAT_XZ, filters=[{"id": lzma.FILTER_LZMA2, "preset": 9 | lzma.PRESET_EXTREME, "dict_size": min(size, 1 << 26)}])


def raw_deflate(data):
    packer = zlib.compressobj(9, zlib.DEFLATED, -15)
    return packer.compress(data) + packer.flush()


def zstd_bare(data):
    """Zstandard without its magic number, content size or checksum: what is left when both sides know the framing."""
    params = zstandard.ZstdCompressionParameters.from_level(19, format=zstandard.FORMAT_ZSTD1_MAGICLESS, write_content_size=False)
    return zstandard.ZstdCompressor(compression_params=params).compress(data)


def stream_frames(data):
    """An event stream as its start and its frames, the closing frame included. A frame is two varints, a 2-byte tag, the body and a 4-byte checksum."""
    start = 13 + int.from_bytes(data[9:13], "little")
    frames, at = [], start
    while at < len(data):
        length, after = read_varint(data, at)
        _, after = read_varint(data, after)
        end = after + 2 + length + 4
        frames.append(data[at:end])
        at = end
    return data[:start], frames


def stream_resealed(start, frames):
    """The frames in the order given with every checksum worked out again, as someone who rearranges a stream on purpose would. Each checksum is the start of the SHA-256 of everything before it."""
    out, chain = [start], hashlib.sha256(start).digest()
    for frame in frames:
        chain = hashlib.sha256(chain + frame[:-4]).digest()
        out.append(frame[:-4] + chain[:4])
    return b"".join(out)


# ---------------------------------------------------------------- job 1: pack

def cut_messages(count, size, wanted):
    """Start lines of `wanted` messages of `size` events, evenly spread, not overlapping."""
    wanted = max(1, min(wanted, count // size))
    step = (count - size) // (wanted - 1) if wanted > 1 else 0
    return [i * step for i in range(wanted)]


def brotli_sizes(bench, blobs):
    """Brotli through Node, which has it built in; one process for all the blobs."""
    name = bench.write("brotli.bin", b"".join(len(b).to_bytes(4, "little") + b for b in blobs))
    out = json.loads(node(HERE / "brotli_sizes.mjs", bench.work / name))
    (bench.work / name).unlink()
    return out


def kute_check(data):
    """Bytes of checksum at the end of a .kute container: 8 in formats 3 and 4, none in formats 1 and 2 (KUTE 0.10 and earlier)."""
    assert data[:4] == b"KUTE"
    return 8 if data[4] in (3, 4) else 0


def kute_ids_start(data):
    """Where the token ids begin: after the magic, the header length and the header."""
    return 9 + int.from_bytes(data[5:9], "little")


def kute_body(data):
    """Bytes of a .kute container between its header and its checksum: the token ids alone."""
    return len(data) - kute_ids_start(data) - kute_check(data)


def kute_resealed(data):
    """The same container with its checksum worked out again, as someone who changes it on purpose would. Formats without one come back as they are."""
    if not kute_check(data):
        return data
    return data[:-8] + hashlib.sha256(data[:-8]).digest()[:8]


def job_pack(bench, fmt, corpus, size, vocabs, report):
    train, test = corpus["train"], corpus["test"]
    plain = PlainCoding.trained(fmt, train)
    fixed = PlainCoding.fixed(fmt)
    columns = {}
    if zstandard:
        columns["plain columns, format tables, zstd -19 a column"] = PlainColumns(fmt, zstandard.ZstdCompressor(level=19).compress, zstandard.ZstdDecompressor().decompress)
    columns["plain columns, format tables, xz -9e a column"] = PlainColumns(fmt, xz, lzma.decompress)
    classes = {str(k): [(s, s + k) for s in cut_messages(len(test.lines), k, n)] for k, n in MESSAGES[size].items()}
    classes["whole"] = [(0, len(test.lines))]
    order = list(classes)
    TRAINED, FIXED = "plain coding, tables from training", "plain coding, format tables"

    def record_forms(records, lines):
        short = [fmt.short(r) for r in records]
        forms = {"JSON": b"".join(line + b"\n" for line in lines), "JSON, renamed": b"".join(canon(s) + b"\n" for s in short)}
        if cbor2:
            forms["CBOR"] = b"".join(cbor2.dumps(r) for r in records)
            forms["CBOR, renamed"] = b"".join(cbor2.dumps(s) for s in short)
        if msgpack:
            forms["MessagePack"] = b"".join(msgpack.packb(r) for r in records)
            forms["MessagePack, renamed"] = b"".join(msgpack.packb(s) for s in short)
        forms[TRAINED] = plain.encode(records)
        forms[FIXED] = fixed.encode(records)
        return forms

    def symbol_forms(symbols):
        return {"symbols as text": b"".join(s.encode() + b"\n" for s in symbols), "symbols as fixed 1-byte codes": bytes(fmt.code[s] for s in symbols)}

    # The exactness of every rewriting is checked on every test event before any size is taken.
    exact = {"renaming": all(canon(fmt.long(fmt.short(r))) == line for r, line in zip(test.records, test.lines))}
    for name, coder in {TRAINED: plain, FIXED: fixed, **columns}.items():
        exact[name] = [canon(r) for r in coder.decode(coder.encode(test.records))] == test.lines
    if not all(exact.values()):
        raise SystemExit(f"a rewriting does not give the records back: {exact}")

    # Zstandard dictionaries, one per form, trained on 10-event messages cut from the training stream.
    train_cuts = [(s, s + 10) for s in cut_messages(len(train.lines), 10, 4000)]
    zdict = {}
    if zstandard:
        samples = collections.defaultdict(list)
        for a, b in train_cuts:
            for name, data in {**record_forms(train.records[a:b], train.lines[a:b]), **symbol_forms(train.symbols[a:b])}.items():
                samples[name].append(data)
        for name, blobs in samples.items():
            try:
                zdict[name] = zstandard.train_dictionary(ZDICT_BYTES, blobs)
            except zstandard.ZstdError:
                pass

    def squeeze(table, forms_of, context, frameless=False):
        """Every form with every general compressor, for every message. table[method] = {class: [bytes]}."""
        seconds = collections.Counter()
        blobs, owners = [], []

        def take(method, cls, pack, data):
            start = time.perf_counter()
            table[method][cls].append(len(pack(data)))
            seconds[method, cls] += time.perf_counter() - start

        for cls in order:
            for a, b in classes[cls]:
                for form, data in forms_of(a, b).items():
                    table[form][cls].append(len(data))
                    take(f"{form} + gzip -9", cls, lambda d: gzip.compress(d, 9, mtime=0), data)
                    take(f"{form} + xz -9e", cls, xz, data)
                    if frameless:
                        take(f"{form} + deflate -9, no frame header", cls, raw_deflate, data)
                    if zstandard:
                        take(f"{form} + zstd -19", cls, zstandard.ZstdCompressor(level=19).compress, data)
                        if frameless:
                            take(f"{form} + zstd -19, no frame header", cls, zstd_bare, data)
                        if form in zdict:
                            method = f"{form} + zstd -19 with a trained dictionary"
                            table[method][cls].append(len(zstandard.ZstdCompressor(level=19, dict_data=zdict[form]).compress(data)))
                            context[method] = len(zdict[form].as_bytes())
                    blobs.append(data)
                    owners.append((f"{form} + brotli -q 11", cls))
        for (method, cls), (packed, ms) in zip(owners, brotli_sizes(bench, blobs)):
            table[method][cls].append(packed)
            seconds[method, cls] += ms / 1000
        return seconds

    new_table = lambda: collections.defaultdict(lambda: {cls: [] for cls in order})
    records, symbols = new_table(), new_table()
    context = {TRAINED: plain.bytes}
    for suffix in (" + gzip -9", " + zstd -19", " + brotli -q 11", " + xz -9e"):
        context[TRAINED + suffix] = plain.bytes
    seconds = squeeze(records, lambda a, b: record_forms(test.records[a:b], test.lines[a:b]), context)
    seconds.update(squeeze(symbols, lambda a, b: symbol_forms(test.symbols[a:b]), context, frameless=True))
    if TRAINED + " + zstd -19 with a trained dictionary" in context:
        context[TRAINED + " + zstd -19 with a trained dictionary"] += plain.bytes
    # The column store carries its own compressor, so it is one row, not one per compressor.
    for name, coder in columns.items():
        for cls in order:
            for a, b in classes[cls]:
                start = time.perf_counter()
                records[name][cls].append(len(coder.encode(test.records[a:b])))
                seconds[name, cls] += time.perf_counter() - start

    # KUTE, one process per message and command.
    checks = collections.Counter()
    kute_seconds = collections.Counter()
    peaks = {}
    seen_in_training = set(train.symbols)

    def one(cls, number, a, b):
        base = f"m/{cls}/{number}"
        lines, recs, syms = test.lines[a:b], test.records[a:b], test.symbols[a:b]
        raw = b"".join(line + b"\n" for line in lines)
        out = {}
        bench.write(base + ".jsonl", raw)
        for codec in ("zstd", "zlib"):
            done = bench.run("events", "pack", base + ".jsonl", "--output", f"{base}.{codec}.kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow", "--codec", codec)
            out[f"KUTE events container ({codec} columns)"] = bench.size(f"{base}.{codec}.kev")
            out[f"seconds:KUTE events container ({codec} columns)"] = done.seconds
            if cls == "whole":
                peaks[f"kute events pack, {codec}"] = done.peak
        bench.run("events", "pack", base + ".jsonl", "--output", base + ".old.kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow", "--old-format")
        out[OLD_CONTAINER] = bench.size(base + ".old.kev")
        if cls == "whole":
            # What each new way of writing a column saved, column by column, on the whole stream.
            old_header, new_header = (bench.run("events", "inspect", f"{base}.{form}kev").json() for form in ("old.", "zstd."))
            old_columns = {c["name"]: c for c in old_header["columns"]}
            out["columns"] = {"format": {"old": old_header["format"], "new": new_header["format"]},
                              "header_bytes": {"old": len(canon(old_header)), "new": len(canon(new_header))},
                              "time_order": new_header.get("time_order"),
                              "columns": [{"name": c["name"], "old_kind": old_columns[c["name"]]["kind"], "old_bytes": old_columns[c["name"]]["stored"], "kind": c["kind"], "text": c.get("text"), "bytes": c["stored"]} for c in new_header["columns"]]}
        bench.run("events", "unpack", f"{base}.zstd.kev", "--output", base + ".back", "--max-bytes", len(raw))
        out["exact"] = bench.read(base + ".back") == raw
        # The renamed form with the code written as text, because the container wants the event name as a string.
        bench.write(base + ".short.jsonl", b"".join(canon({**fmt.short(r), "e": str(fmt.code[s])}) + b"\n" for r, s in zip(recs, syms)))
        bench.run("events", "pack", base + ".short.jsonl", "--output", base + ".short.kev", "--symbol-field", "e", "--time-field", "t", "--group-field", "w")
        out["KUTE events container (zstd columns) on the renamed form"] = bench.size(base + ".short.kev")
        bench.write(base + ".ev.jsonl", event_lines(syms))
        rest = b"".join(canon(Format.rest(r)) + b"\n" for r in recs)
        rest_packed = len(zstandard.ZstdCompressor(level=19).compress(rest)) if zstandard else len(gzip.compress(rest, 9, mtime=0))
        for family in ("workflow", "time"):
            for v in (VOCAB_SIZES if cls == "whole" else SMALL_MESSAGE_VOCABS):
                name = f"KUTE tokens, vocabulary {v} trained in {family} order"
                # A name the vocabulary has never seen is carried as text, so that any seed can be packed.
                done = bench.run("encode", "--vocab", vocabs[family, v]["file"], "--input", base + ".ev.jsonl", "--output", base + ".kute", "--unknown", "escape")
                data = bench.read(base + ".kute")
                out["escaped"] = done.json()["escaped_symbols"]
                out["sym:" + name + ": container"] = len(data)
                out["sym:" + name + ": ids alone"] = kute_body(data)
                out["seconds:" + name + ": container"] = done.seconds
                if cls in ("100", "whole"):
                    bench.run("encode", "--vocab", vocabs[family, v]["file"], "--input", base + ".ev.jsonl", "--output", base + ".c.kute", "--compress", "--unknown", "escape")
                    out["sym:" + name + ": container --compress"] = bench.size(base + ".c.kute")
                if family == "time" and v == SPLIT_VOCAB:
                    out["split: KUTE token container for the symbols + the other fields"] = len(data) + rest_packed
                    out["split: KUTE token ids alone for the symbols + the other fields"] = kute_body(data) + rest_packed
                    if cls == "whole":
                        bench.run("decode", "--vocab", vocabs[family, v]["file"], "--input", base + ".kute", "--output", base + ".dec", "--max-units", len(syms))
                        back = [json.loads(line)["event"] for line in bench.read(base + ".dec").splitlines()]
                        out["split_exact"] = [canon({**Format.rest(r), **fmt.from_symbol(s)}) for r, s in zip(recs, back)] == lines
        codes = bytes(fmt.code[s] for s in syms)
        codes_packed = len(zstandard.ZstdCompressor(level=19).compress(codes)) if zstandard else len(gzip.compress(codes, 9, mtime=0))
        out["split: fixed 1-byte codes for the symbols + the other fields"] = min(len(codes), codes_packed) + rest_packed
        return cls, out

    jobs = [(cls, i, a, b) for cls in order for i, (a, b) in enumerate(classes[cls])]
    with ThreadPoolExecutor(max_workers=min(8, os.cpu_count() or 2)) as pool:
        results = list(pool.map(lambda job: one(*job), [j for j in jobs if j[0] != "whole"]))
    # The whole stream is packed alone, after the pool, so that its time is not shared with other work.
    results += [one(*j) for j in jobs if j[0] == "whole"]
    split_exact = container_columns = None
    escaped = collections.Counter()
    for cls, out in results:
        checks["containers checked"] += 1
        checks["containers exact"] += out.pop("exact")
        escaped[cls] += out.pop("escaped")
        split_exact = out.pop("split_exact", split_exact)
        container_columns = out.pop("columns", None) or container_columns
        for name, value in out.items():
            if name.startswith("seconds:"):
                kute_seconds[name[8:], cls] += value
            elif name.startswith("sym:"):
                symbols[name[4:]][cls].append(value)
            else:
                records[name][cls].append(value)
    shutil.rmtree(bench.work / "m")
    seconds.update(kute_seconds)

    # The stream: the whole test stream sent in frames of each message size, in time order. A frame is not a message
    # that stands alone: it is read after every frame before it, so every frame is counted, the first ones included.
    whole_raw = b"".join(line + b"\n" for line in test.lines)
    bench.write("stream/test.jsonl", whole_raw)
    stream_runs = {}
    for cls in order:
        k = len(test.lines) if cls == "whole" else int(cls)
        made = bench.run("events", "stream", "pack", "stream/test.jsonl", "--output", f"stream/{cls}.kes", "--time-field", "t", "--frame-events", k)
        bench.run("events", "stream", "unpack", f"stream/{cls}.kes", "--output", f"stream/{cls}.back", "--max-bytes", len(whole_raw))
        seen = bench.run("events", "stream", "inspect", f"stream/{cls}.kes", "--frames", "--max-bytes", len(whole_raw)).json()
        full = [f["bytes"] for f in seen["frames"] if f["events"] == k]
        warm = full[len(full) // 2:]
        run = {"frame_events": k, "frames": seen["report"]["frames"], "stream_bytes": seen["report"]["stream_bytes"], "start_bytes": seen["report"]["start_bytes"],
               "closing_frame_bytes": seen["report"]["stream_bytes"] - seen["report"]["start_bytes"] - seen["frame_bytes"]["all_frames_of_events"],
               "mean_frame_bytes": round(sum(full) / len(full), 2), "first_frame_bytes": full[0], "largest_frame_bytes": max(full), "smallest_frame_bytes": min(full),
               "mean_frame_bytes_second_half": round(sum(warm) / len(warm), 2), "exact": bench.read(f"stream/{cls}.back") == whole_raw, "pack_seconds": round(made.seconds, 3)}
        # What a frame of the mean size spends on its two numbers, its tag (2 bytes) and its checksum (4).
        run["frame_overhead_bytes"] = 6 + len(varint(max(1, round(run["mean_frame_bytes"]) - 8))) + len(varint(2 * k + 1))
        stream_runs[cls] = run
        checks["streams checked"] += 1
        checks["streams exact"] += run["exact"]
        # One figure a message, as for the other rows: the mean frame, or the whole file when the stream is one frame.
        records[STREAM][cls] = [run["stream_bytes"]] if cls == "whole" else [run["mean_frame_bytes"]] * len(classes[cls])
        if cls == "whole":
            seconds[STREAM, cls] = made.seconds
    context[STREAM] = stream_runs["whole"]["start_bytes"]
    # The same stream without compression of the frames, to see what the memory of recent values does by itself.
    bench.run("events", "stream", "pack", "stream/test.jsonl", "--output", "stream/plain.kes", "--time-field", "t", "--frame-events", len(test.lines), "--codec", "none")
    stream_whole_uncompressed = bench.size("stream/plain.kes")
    shutil.rmtree(bench.work / "stream")

    for (family, v), made in vocabs.items():
        for kind in ("container", "ids alone", "container --compress"):
            context[f"KUTE tokens, vocabulary {v} trained in {family} order: {kind}"] = made["kvfb_bytes"]
    for name in ("split: KUTE token container for the symbols + the other fields", "split: KUTE token ids alone for the symbols + the other fields"):
        context[name] = vocabs["time", SPLIT_VOCAB]["kvfb_bytes"]

    def rows(table):
        out = []
        for method, per in table.items():
            row = {"method": method, "context_bytes": context.get(method, 0), "mean_bytes": {}, "bytes_per_event": {}}
            for cls in order:
                if per[cls]:
                    events = sum(b - a for a, b in classes[cls])
                    row["mean_bytes"][cls] = round(sum(per[cls]) / len(per[cls]), 2)
                    row["bytes_per_event"][cls] = round(sum(per[cls]) / events, 3)
            if (method, "whole") in seconds:
                row["whole_seconds"] = round(seconds[method, "whole"], 4)
            out.append(row)
        return out

    def break_even(table_rows):
        """Events after which a method that needs shared context has paid for sending it once,
        against the smallest method in the same table that needs none and that a reader can check."""
        for cls in order:
            free = [r for r in table_rows if not r["context_bytes"] and cls in r["bytes_per_event"] and "no frame header" not in r["method"]]
            rival = min(free, key=lambda r: r["bytes_per_event"][cls])
            for r in table_rows:
                if r["context_bytes"] and cls in r["bytes_per_event"]:
                    saved = rival["bytes_per_event"][cls] - r["bytes_per_event"][cls]
                    r.setdefault("break_even_events", {})[cls] = math.ceil(r["context_bytes"] / saved) if saved > 0 else None
                    r.setdefault("rival_without_context", {})[cls] = rival["method"]
        return table_rows

    # A ladder of stream sizes: where does the events container start to win, and against what?
    def ladder_rivals(recs, lines, heavy=True):
        short = [fmt.short(r) for r in recs]
        raw = b"".join(line + b"\n" for line in lines)
        coded = fixed.encode(recs)
        forms = {"JSON + gzip -9": lambda: len(gzip.compress(raw, 9, mtime=0)), "JSON + xz -9e": lambda: len(xz(raw)),
                 FIXED + " + xz -9e": lambda: len(xz(coded))}
        if zstandard:
            forms["JSON + zstd -19"] = lambda: len(zstandard.ZstdCompressor(level=19).compress(raw))
        for name, coder in columns.items():
            forms[name] = lambda coder=coder: len(coder.encode(recs))
        got = {name: make() for name, make in forms.items() if heavy or not name.startswith("JSON + xz")}
        blobs = {"JSON + brotli -q 11": raw} if heavy else {}
        blobs[FIXED + " + brotli -q 11"] = coded
        if msgpack:
            packed = b"".join(msgpack.packb(s) for s in short)
            got["MessagePack, renamed + xz -9e"] = len(xz(packed))
            blobs["MessagePack, renamed + brotli -q 11"] = packed
        for name, (n, _) in zip(blobs, brotli_sizes(bench, list(blobs.values()))):
            got[name] = n
        return got

    def ladder_kute(name, recs, lines):
        bench.write(name + ".jsonl", b"".join(line + b"\n" for line in lines))
        bench.run("events", "pack", name + ".jsonl", "--output", name + ".kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow")
        bench.write(name + ".short.jsonl", b"".join(canon({**fmt.short(r), "e": str(fmt.code[Format.symbol(r)])}) + b"\n" for r in recs))
        bench.run("events", "pack", name + ".short.jsonl", "--output", name + ".short.kev", "--symbol-field", "e", "--time-field", "t", "--group-field", "w")
        return {"KUTE events container (zstd columns)": bench.size(name + ".kev"), "KUTE events container (zstd columns) on the renamed form": bench.size(name + ".short.kev")}

    steps = [{"stream": "test", "events": n} for n in LADDER if n < len(test.lines)] + [{"stream": "test", "events": len(test.lines)}]
    for step in steps:
        n = step["events"]
        step["bytes"] = {**ladder_rivals(test.records[:n], test.lines[:n]), **ladder_kute(f"ladder/{n}", test.records[:n], test.lines[:n])}
    if len(train.lines) > 2 * len(test.lines):
        # One rung above the test stream: the training stream, the strongest rivals only (JSON with Brotli or xz is slow here).
        steps.append({"stream": "train", "events": len(train.lines), "bytes": {**ladder_rivals(train.records, train.lines, heavy=False), **ladder_kute("ladder/train", train.records, train.lines)}})
    shutil.rmtree(bench.work / "ladder")

    # The whole stream regrouped by workflow, which is the order the workflow vocabularies were trained in.
    groups = test.by_workflow()
    regrouped = [test.symbols[i] for g in groups.values() for i in g]
    bench.write("regrouped.ev.jsonl", event_lines(regrouped))
    by_workflow = {}
    codes = bytes(fmt.code[s] for s in regrouped)
    by_workflow["symbols as fixed 1-byte codes"] = len(codes)
    by_workflow["symbols as fixed 1-byte codes + gzip -9"] = len(gzip.compress(codes, 9, mtime=0))
    by_workflow["symbols as fixed 1-byte codes + xz -9e"] = len(xz(codes))
    if zstandard:
        by_workflow["symbols as fixed 1-byte codes + zstd -19"] = len(zstandard.ZstdCompressor(level=19).compress(codes))
    by_workflow["symbols as fixed 1-byte codes + brotli -q 11"] = brotli_sizes(bench, [codes])[0][0]
    for v in VOCAB_SIZES:
        bench.run("encode", "--vocab", vocabs["workflow", v]["file"], "--input", "regrouped.ev.jsonl", "--output", "regrouped.kute", "--unknown", "escape")
        by_workflow[f"KUTE tokens, vocabulary {v} trained in workflow order: ids alone"] = kute_body(bench.read("regrouped.kute"))
        bench.run("encode", "--vocab", vocabs["workflow", v]["file"], "--input", "regrouped.ev.jsonl", "--output", "regrouped.c.kute", "--compress", "--unknown", "escape")
        by_workflow[f"KUTE tokens, vocabulary {v} trained in workflow order: container --compress"] = bench.size("regrouped.c.kute")

    # An estimate made here, not by KUTE: what a field that never changes within a workflow takes when it is
    # written for every event, as the container does, and when it is written once a workflow.
    fixed_estimate = None
    if zstandard:
        squeezed = lambda blob: len(zstandard.ZstdCompressor(level=19).compress(blob))
        fixed_estimate = {}
        for field in sorted({k for r in test.records for k in r} - {"workflow", "t", "state"}):
            once = {}
            if all(once.setdefault(r["workflow"], r[field]) == r[field] for r in test.records if field in r):
                fixed_estimate[field] = {"a_value_an_event_bytes": squeezed(b"\n".join(canon(r[field]) for r in test.records if field in r)),
                                         "a_value_a_workflow_bytes": squeezed(b"\n".join(canon(v) for v in once.values())), "events_with_the_field": sum(field in r for r in test.records), "workflows_with_the_field": len(once)}

    unseen = [s for s in test.symbols if s not in seen_in_training]
    report["pack"] = {
        "input": "test.jsonl, cut in time order as the events arrive",
        "messages": {cls: len(classes[cls]) for cls in order},
        "events_in_whole": len(test.lines),
        "settings": {
            "gzip": "Python gzip, level 9, mtime 0",
            "zstd": f"python-zstandard {zstandard.__version__}, level 19" if zstandard else "not installed",
            "zstd dictionary": f"{ZDICT_BYTES} bytes asked, trained on {len(train_cuts)} ten-event messages from train.jsonl, one per form; one setting tried",
            "brotli": "Node zlib, quality 11, window 22 bits",
            "xz": "Python lzma, preset 9 with the extreme flag, the .xz container; the dictionary is cut to the input's size, which changes no output size",
            "no frame header": "symbols table only: Zstandard without magic number, content size or checksum, and deflate without the gzip wrapper. A general compressor with the same framing taken off as `ids alone` has",
            "CBOR": "cbor2 defaults, one item per event" if cbor2 else "not installed",
            "MessagePack": "msgpack defaults, one item per event" if msgpack else "not installed",
            "renamed": "keys of one letter; session, workflow and agent as numbers; progress in hundredths; thing, state and act as one number from a fixed table of every symbol the format allows; reason as its place in the format's list. Exact both ways, checked on every test event.",
            TRAINED: "symbols and agents numbered by frequency in train.jsonl (that numbering is the shared context), a flags byte, the rest as variable-length numbers, time as the difference from the event before in the message. Exact both ways, checked on every test event.",
            FIXED: "the same coding with the symbol numbered from the renaming step's fixed table and the agent by its own number: nothing learned, so no shared context. Exact both ways, checked on every test event.",
            "plain columns, format tables": "the same numbers, one column per field, each column compressed by itself when that is smaller, a length before each. A hand-written column store of about fifty lines, with no shared context. Exact both ways, checked on every test event.",
            "KUTE events container": "kute events pack --symbol-field state --time-field t --group-field workflow; one setting tried. The row with --old-format is the same command writing only what KUTE 0.10 wrote, to show what the new ways of storing ids changed",
            "KUTE events stream": "kute events stream pack --time-field t --frame-events N on the whole test stream in time order, N the size of the message; the default codec (zstd on a frame's body when that is smaller); one setting tried. The figure is the mean over every full frame of the stream, the first ones included, not over the sampled messages the other rows use. The shared context is the start of the stream, sent once. A frame cannot be read without every frame before it; the other rows' messages each stand alone",
            "KUTE tokens": "kute encode --unknown escape, the symbol stream only; ids alone is the container without its header",
            "split": f"symbols as KUTE tokens (vocabulary {SPLIT_VOCAB}, time order) or as fixed codes, beside the other fields as canonical JSON with zstd -19",
        },
        "records": break_even(rows(records)),
        "symbols_only": break_even(rows(symbols)),
        "symbols_only_whole_regrouped_by_workflow": by_workflow,
        "ladder": steps,
        "names_not_seen_in_training": {"events_in_whole": len(unseen), "symbols": sorted(set(unseen)), "kute_escaped": dict(escaped),
                                       "note": "token sizes include these names carried as text; fixed codes cover every symbol the format allows and need no such fallback"},
        "events_container_round_trips": dict(checks),
        "container_columns": container_columns,
        "fields_fixed_within_a_workflow_estimate": fixed_estimate,
        "stream": {"runs": stream_runs, "whole_stream_one_frame_uncompressed_bytes": stream_whole_uncompressed},
        "rewritings_exact": exact,
        "split_round_trip_exact_on_whole": split_exact,
        "peak_memory_bytes": peaks,
        "plain_dictionary_bytes": plain.bytes,
    }


# ---------------------------------------------------------------- job 2: name recurring patterns

def contains(seq, part):
    return any(seq[i:i + len(part)] == part for i in range(len(seq) - len(part) + 1))


def job_name(bench, fmt, corpus, truth, vocabs, report):
    train = corpus["train"]
    motifs = {name: list(shapes) for name, shapes in truth["motifs"].items()}
    groups = train.by_workflow()
    letter = {}
    chars = lambda symbols: "".join(letter.setdefault(s, chr(0x100 + len(letter))) for s in symbols)
    joined = "\uffff".join(chars([train.symbols[i] for i in g]) for g in groups.values())

    # The truth, searched for again here: every planted motif on every thing, with its count.
    planted = collections.Counter()
    for g in groups.values():
        shapes = [Format.shape(train.symbols[i]) for i in g]
        thing = train.records[g[0]]["thing"]
        for name, motif in motifs.items():
            planted[thing, name] += sum(shapes[i:i + len(motif)] == motif for i in range(len(shapes) - len(motif) + 1))
    by_motif = collections.Counter()
    for (thing, name), n in planted.items():
        by_motif[name] += n
    truth_counts = truth["streams"]["train"]["motifs"]
    targets = {pair for pair, n in planted.items() if n >= 5}
    present = sorted(name for name, n in by_motif.items() if n)

    def score(found):
        """found: list of (symbols, count), in the method's own order. Sorts each run of two or more events into one of four kinds."""
        kinds = collections.Counter()
        named, exact_pairs, shown = set(), set(), []
        first_exact = set()
        for place, (symbols, count) in enumerate(found):
            shapes = [Format.shape(s) for s in symbols]
            things = {Format.thing(s) for s in symbols}
            inside = joined.count(chars(symbols))
            hits = [name for name, motif in motifs.items() if contains(shapes, motif)]
            if inside == 0:
                kind = "false: spans two workflows"
            elif any(motifs[name] == shapes for name in hits):
                kind = "found: is a planted motif"
                exact_pairs.update((next(iter(things)), name) for name in hits if motifs[name] == shapes)
                if place < len(targets):
                    first_exact.update((next(iter(things)), name) for name in hits if motifs[name] == shapes)
            elif hits:
                kind = "found: contains a planted motif"
            else:
                kind = "other: a real run inside one workflow that was not planted by name"
            if inside:
                named.update((next(iter(things)), name) for name in hits)
            kinds[kind] += 1
            shown.append({"thing": "+".join(sorted(t.split(".")[-1] for t in things)), "shapes": shapes, "count": count, "inside_one_workflow": inside, "kind": kind, "motifs": hits})
        shown.sort(key=lambda t: -t["count"])
        return {
            "runs": len(found),
            "kinds": dict(kinds),
            "planted_pairs": len(targets),
            "planted_pairs_found": len(targets & named),
            "planted_pairs_found_exactly": len(targets & exact_pairs),
            # Ranking: of the first N runs a method lists, N being the number of planted pairs, how many are a planted pair exactly.
            "planted_pairs_exactly_in_first_n": len(targets & first_exact),
            "motifs_found": sorted({name for thing, name in named & targets}),
            "motifs_missed": sorted(set(present) - {name for thing, name in named}),
            "pairs_missed": sorted(f"{thing.split('.')[-1]}: {name} ({planted[thing, name]})" for thing, name in targets - named)[:40],
            "top": shown[:15],
        }

    out = {"planted": {"motifs_present_in_train": present, "motif_counts": dict(by_motif), "agrees_with_truth_file": all(truth_counts.get(k, 0) == v for k, v in by_motif.items()),
                       "pairs_of_thing_and_motif_seen_5_times_or_more": len(targets)}, "vocabularies": {}}
    for (family, v), made in vocabs.items():
        tokens = json.loads(bench.read(made["file"]))["tokens"]
        used = collections.Counter(bench.run("encode", "--vocab", made["file"], "--input", f"train.{family}.ev.jsonl").json()["ids"])
        runs = sorted(((t["symbols"], used[t["id"]]) for t in tokens if len(t["symbols"]) > 1), key=lambda run: -run[1])
        scored = score(runs)
        scored["tokens"] = len(tokens)
        scored["count_is"] = "times the token is used when the training stream is encoded with this vocabulary"
        scored["never_used"] = sum(1 for _, n in runs if n == 0)
        out["vocabularies"][f"{family} order, {v}"] = scored

    # `kute discover` reads workflows as separate records, so nothing it finds can span two.
    bench.write("train.timed.jsonl", timed_lines(train))
    done = bench.run("discover", "--input", "train.timed.jsonl", "--symbol-field", "event", "--time-field", "t", "--time-unit", "ms", "--group-field", "workflow",
                     "--window", "0", "--top", "5000", "--control", "--output", "discover.json")
    found = json.loads(bench.read("discover.json"))
    patterns = [(p["symbols"], p["support"]) for p in found["discovery"]["patterns"] if p["kind"] == "contiguous"]
    scored = score(patterns)
    scored.update({"count_is": "support: occurrences in the training stream", "seconds": round(done.seconds, 2), "peak_memory_bytes": found.get("peak_memory_bytes"),
                   "settings": "--group-field workflow --window 0 --top 5000, other settings default. Two settings tried: --top 500 came first and cut the list off at 500 patterns on the full corpus (63 of 108 planted pairs found)",
                   "shuffled_control": {k: found["control"][k] for k in ("patterns", "coverage")} if found.get("control") else None,
                   "coverage": found["discovery"]["coverage"]})
    scored["order_is"] = "the order kute discover lists them in"
    out["discover"] = scored

    # The plain rival: count every run of 2 to 8 events inside workflows, with no KUTE at all.
    grams = collections.Counter()
    for g in groups.values():
        symbols = [train.symbols[i] for i in g]
        for length in range(2, 9):
            for i in range(len(symbols) - length + 1):
                grams[tuple(symbols[i:i + length])] += 1
    ranked = [(list(k), n) for k, n in sorted(grams.items(), key=lambda kv: (-kv[1], kv[0]))]
    out["plain_counts"] = {
        "every run of 2 or 3 events seen 5 times or more": score([(k, n) for k, n in ranked if len(k) <= 3 and n >= 5]),
        f"the {len(patterns)} most common runs of 2 to 8 events": score(ranked[:len(patterns)]),
        "note": "counted inside workflows, so no run can span two; ordered by count. The second row takes as many runs as kute discover listed",
    }
    report["name"] = out


# ---------------------------------------------------------------- job 3: next event and drift

def tables(sequences, order=3):
    counts = [collections.defaultdict(collections.Counter) for _ in range(order + 1)]
    for seq in sequences:
        history = ["^"]
        for s in seq:
            for o in range(min(order, len(history)) + 1):
                counts[o][tuple(history[len(history) - o:])][s] += 1
            history.append(s)
    return counts


def baseline_scores(counts, sequences, min_count=5):
    """Top-1 accuracy of three tables built from the training stream, on other workflows."""
    best = [{ctx: (c.most_common(1)[0][0], sum(c.values())) for ctx, c in level.items()} for level in counts]
    common = best[0][()][0]
    alphabet = len(counts[0][()])
    total = best[0][()][1]
    hits = collections.Counter()
    bits = collections.Counter()
    events = first = 0
    for seq in sequences:
        history = ["^"]
        for position, s in enumerate(seq):
            events += 1
            first += position == 0
            hits["most common event"] += s == common
            one = best[1].get((history[-1],))
            guess = one[0] if one else common
            hits["first-order table"] += s == guess
            hits["first-order table, first event of a workflow"] += (s == guess) and position == 0
            guess = common
            for o in range(min(3, len(history)), 0, -1):
                found = best[o].get(tuple(history[len(history) - o:]))
                if found and found[1] >= min_count:
                    guess = found[0]
                    break
            hits["table of up to three past events"] += s == guess
            # Add-one smoothing, with one share for names never seen.
            bits["most common event"] -= math.log2((counts[0][()][s] + 1) / (total + alphabet + 1))
            level = counts[1].get((history[-1],))
            if level:
                bits["first-order table"] -= math.log2((level[s] + 1) / (one[1] + alphabet + 1))
            else:
                bits["first-order table"] -= math.log2((counts[0][()][s] + 1) / (total + alphabet + 1))
            history.append(s)
    out = {name: {"top1_accuracy": round(hits[name] / events, 4)} for name in ("most common event", "first-order table", "table of up to three past events")}
    for name in bits:
        out[name]["bits_per_event_add_one"] = round(bits[name] / events, 4)
    out["first-order table"]["top1_on_first_events"] = round(hits["first-order table, first event of a workflow"] / max(first, 1), 4)
    out["first-order table"]["top1_on_later_events"] = round((hits["first-order table"] - hits["first-order table, first event of a workflow"]) / max(events - first, 1), 4)
    out["events"], out["first_events"] = events, first
    return out


def sequences(stream, indexes=None):
    groups = {}
    for i in (range(len(stream.records)) if indexes is None else indexes):
        groups.setdefault(stream.records[i]["workflow"], []).append(stream.symbols[i])
    return list(groups.values())


def job_predict(bench, fmt, corpus, truth, labels, report):
    train, test, drift = corpus["train"], corpus["test"], corpus["drift"]
    shift = train.records[-1]["t"] + 1
    change = truth["drift"]
    cut_line = change["first_line"] - 1
    new_things = set(change["changes"][2]["things"])

    def predict(name, held, windows):
        """Train then `held` as one file, cut where the held-out part begins."""
        bench.write(name, timed_lines(train) + held)
        held_events = held.count(b"\n")
        fraction = held_events / (len(train.lines) + held_events)
        done = bench.run("predict", "--input", name, "--symbol-field", "event", "--time-field", "t", "--time-unit", "ms", "--group-field", "workflow",
                         "--holdout-fraction", f"{fraction:.9f}", "--windows", windows, "--resamples", 200)
        out = done.json()
        (bench.work / name).unlink()
        return out, {"seconds": round(done.seconds, 2), "peak_memory_bytes": done.peak, "held_out_events_wanted": held_events, "held_out_events_got": out["held_out_events"]}

    control, control_run = predict("predict.test.jsonl", timed_lines(test, shift=shift), 4)
    counts = tables(sequences(train))
    python = baseline_scores(counts, sequences(test))
    accuracy = {
        "held_out": "test.jsonl: workflows and sessions that are not in train.jsonl",
        "kute_predict": {name: {"top1_accuracy": round(control[name]["top1_accuracy"], 4), "bits_per_event": round(control[name]["bits_per_event"], 4),
                                "calibration_error": round(control[name]["calibration_error"], 4)} for name in ("frequency", "previous", "context")},
        "kute_context_over_previous_bits": control["context_over_previous"],
        "python_tables": python,
        "kute_run": control_run,
        "alphabet": control["alphabet"],
    }

    # Drift by prediction: does surprise rise after the change?
    def limit(windows):
        bits = [w["context_bits"] for w in windows]
        return bits, max(bits) + (max(bits) - min(bits))

    label = {l["workflow"]: l for l in labels if l["stream"] == "drift"}
    after = lambda i: i >= cut_line
    dev = "sc.sigil.development"
    keep = {
        "everything that changed": lambda i, l: True,
        "without the new things": lambda i, l: not (after(i) and l["thing"] in new_things),
        "without the new things and the new order": lambda i, l: not (after(i) and (l["thing"] in new_things or l["pattern"] == "blocked_failed")),
        "timing only (also without development, in both halves)": lambda i, l: l["thing"] != dev and not (after(i) and (l["thing"] in new_things or l["pattern"] == "blocked_failed")),
    }
    # The last stream has no development events, so its control has none either.
    no_dev, _ = predict("predict.test.jsonl", timed_lines(test, [i for i, r in enumerate(test.records) if r["thing"] != dev], shift=shift), 4)
    by_prediction = {"rule": "set before the drift stream was read: a window is flagged when its context bits per event exceed the control's highest window by more than the control's own spread",
                     "streams": {}}
    for name, rule in keep.items():
        bits, threshold = limit((no_dev if name.startswith("timing only") else control)["windows"])
        indexes = [i for i, r in enumerate(drift.records) if rule(i, label[r["workflow"]])]
        out, run = predict("predict.drift.jsonl", timed_lines(drift, indexes, shift=shift), 8)
        windows = []
        for w in out["windows"]:
            side = "after" if w["from_time"] >= change["t"] + shift else "before" if w["to_time"] < change["t"] + shift else "across"
            windows.append({"side": side, "events": w["events"], "context_bits": round(w["context_bits"], 4), "previous_bits": round(w["previous_bits"], 4), "flagged": w["context_bits"] > threshold})
        flagged = lambda side: sum(w["flagged"] for w in windows if w["side"] == side)
        count = lambda side: sum(1 for w in windows if w["side"] == side)
        py = {"before": baseline_scores(counts, sequences(drift, [i for i in indexes if not after(i)])), "after": baseline_scores(counts, sequences(drift, [i for i in indexes if after(i)]))}
        by_prediction["streams"][name] = {
            "control_windows_context_bits": [round(b, 4) for b in bits], "threshold_bits": round(threshold, 4),
            "windows": windows, "flagged_before": f"{flagged('before')} of {count('before')}", "flagged_after": f"{flagged('after') + flagged('across')} of {count('after') + count('across')}",
            "noticed": flagged("before") == 0 and flagged("after") + flagged("across") > 0, "false_alarm": flagged("before") > 0,
            "unseen_symbol_events": out["unseen_symbol_events"], "run": run,
            "python_first_order_top1": {side: py[side]["first-order table"]["top1_accuracy"] for side in py},
        }

    # Drift by what appears: `kute live` lists patterns new in each window.
    pane = math.ceil(drift.records[-1]["t"] / 9)

    def live(name, stream, cap):
        bench.write(name, timed_lines(stream))
        done = bench.run("live", name, "--symbol-field", "event", "--time-field", "t", "--group-field", "workflow", "--pane", pane, "--max-patterns", cap)
        windows, seen = [], set()
        for line in done.out.splitlines():
            window = json.loads(line).get("window")
            if not window:
                continue
            known = {p["content_hash"]: p["symbols"] for p in window["patterns"]}
            # `appeared` compares with the window before only. `first` is kept here: not in any earlier window.
            first = [symbols for h, symbols in known.items() if h not in seen]
            seen.update(known)
            planted = lambda found: sum(1 for p in found if Format.thing(p[0]) in new_things or contains([Format.shape(s) for s in p], ["blocked", "failed"]))
            side = "after" if window["start"] >= change["t"] else "before" if window["end"] <= change["t"] else "across"
            windows.append({"start": window["start"], "end": window["end"], "side": side, "events": window["events"], "patterns": len(window["patterns"]), "appeared": len(window["appeared"]),
                            "appeared_planted": planted([known[h] for h in window["appeared"] if h in known]), "first_seen": len(first), "first_seen_planted": planted(first),
                            "first_seen_blocked_then_failed": sum(1 for p in first if contains([Format.shape(s) for s in p], ["blocked", "failed"])), "vanished": len(window["vanished"])})
        return windows, round(done.seconds, 2)

    total = lambda ws, key, sides: sum(w[key] for w in ws[1:] if w["side"] in sides)
    by_appearance = {
        "settings": f"--group-field workflow --pane {pane} (a ninth of the drift stream's length), other settings default",
        "settings_tried": "two: the default of 100 patterns a report came first; the list was full in every window, so what entered and left it was mostly churn at the cut-off. --max-patterns 100000 is the second",
        "note": "the first window of a run has nothing to be compared with and is left out of the counts. `appeared` is what kute live reports, against the window before; first seen is worked out in this script, against every earlier window",
        "runs": {},
    }
    for label, cap in (("100 patterns a report (the default)", 100), ("every pattern (--max-patterns 100000)", 100000)):
        drift_windows, live_seconds = live("live.drift.jsonl", drift, cap)
        control_windows, _ = live("live.test.jsonl", test, cap)
        for w in control_windows:
            w["side"] = "before"
        by_appearance["runs"][label] = {
            "drift_windows": drift_windows, "control_windows": control_windows, "seconds": live_seconds,
            "kute_appeared": {"before_the_change": total(drift_windows, "appeared", ("before",)), "after_the_change": total(drift_windows, "appeared", ("across", "after")),
                              "after_the_change_planted": total(drift_windows, "appeared_planted", ("across", "after")), "control": total(control_windows, "appeared", ("before",))},
            "first_seen_in_the_run": {"before_the_change": total(drift_windows, "first_seen", ("before",)), "after_the_change": total(drift_windows, "first_seen", ("across", "after")),
                                      "after_the_change_planted": total(drift_windows, "first_seen_planted", ("across", "after")),
                                      "after_the_change_blocked_then_failed": total(drift_windows, "first_seen_blocked_then_failed", ("across", "after")),
                                      "control": total(control_windows, "first_seen", ("before",))},
        }

    # Drift in timing: the symbols are the same, only `t` shows it. Two `kute discover` reports are compared here.
    def durations(name, stream, indexes):
        bench.write(name, timed_lines(stream, indexes))
        bench.run("discover", "--input", name, "--symbol-field", "event", "--time-field", "t", "--time-unit", "ms", "--group-field", "workflow", "--window", "0", "--top", "200", "--output", name + ".json")
        found = json.loads(bench.read(name + ".json"))
        patterns = found["discovery"]["patterns"]
        return {tuple(patterns[t["pattern"]]["symbols"]): t["duration"] for t in found["events"]["timing"] if patterns[t["pattern"]]["kind"] == "contiguous"}

    def ratios(first, second):
        both = [(k, first[k], second[k]) for k in first if k in second and first[k]["occurrences"] >= 20 and second[k]["occurrences"] >= 20 and first[k]["median"] > 0
                and Format.thing(k[0]) != "sc.sigil.development"]
        values = [b["median"] / a["median"] for _, a, b in both]
        return {"patterns_compared": len(values), "median_ratio_of_medians": round(statistics.median(values), 3) if values else None,
                "share_with_ratio_1.5_or_more": round(sum(v >= 1.5 for v in values) / len(values), 3) if values else None}

    half = len(test.records) // 2
    timing = {
        "what": "median time from the first to the last event of each recurring run, second period over first; runs on development are left out because its mix of workflows also changed",
        "rule": "set before reading: noticed when the middle ratio is 1.5 or more in the drift stream and between 0.8 and 1.25 in the control",
        "drift": ratios(durations("time.before.jsonl", drift, range(cut_line)), durations("time.after.jsonl", drift, [i for i in range(cut_line, len(drift.records)) if drift.records[i]["thing"] not in new_things])),
        "control": ratios(durations("time.c1.jsonl", test, range(half)), durations("time.c2.jsonl", test, range(half, len(test.records)))),
        "how": "kute discover has no way to compare two periods; this script reads two reports and divides",
    }
    d, c = timing["drift"]["median_ratio_of_medians"], timing["control"]["median_ratio_of_medians"]
    timing["noticed"] = bool(d and c and d >= 1.5 and 0.8 <= c <= 1.25)

    report["predict"] = {"next_event": accuracy, "drift_by_prediction": by_prediction, "drift_by_appearance": by_appearance, "drift_in_timing": timing,
                         "change": {"line": change["first_line"], "t": change["t"], "kinds": [c["kind"] + ": " + c["what"] for c in change["changes"]]}}


# ---------------------------------------------------------------- job 4: a stable vocabulary

def job_stable(bench, fmt, corpus, truth, report):
    train, test, drift = corpus["train"], corpus["test"], corpus["drift"]
    held_state = "unknown"
    out = {"held_out_state": held_state}

    def without_state(stream):
        groups = stream.by_workflow()
        return [stream.symbols[i] for g in groups.values() if not any(stream.records[i]["state"] == held_state for i in g) for i in g]

    # 0.1.0 has never seen the state `unknown`, nor the things that arrive in the drift stream.
    old_train = without_state(train)
    bench.write("stable/train.ev.jsonl", event_lines(old_train))
    made = bench.run("train", "--input", "stable/train.ev.jsonl", "--id", "example:ui:events", "--algorithm", "sequence-bpe", "--adapter", "jsonl-events", "--adapter-option", "field=event",
                     "--vocab-size", STABLE_VOCAB, "--embed-test-vectors", "--output", "stable/v1.kvf", "--force").json()
    v1 = json.loads(bench.read("stable/v1.kvf"))
    known = {t["symbols"][0] for t in v1["tokens"] if t["kind"] == "symbol"}
    seen_later = dict.fromkeys(s for stream in (train, test, drift) for s in stream.symbols)
    new_symbols = [s for s in seen_later if s not in known]
    out["v1"] = {"tokens": made["summary"]["tokens"], "digest": made["summary"]["digest"], "test_vectors": made["summary"]["test_vectors"], "file_bytes": bench.size("stable/v1.kvf")}
    out["new_symbols"] = {"count": len(new_symbols), "new_state": sum(Format.shape(s) == held_state for s in new_symbols),
                          "new_things": sorted({Format.thing(s) for s in new_symbols if Format.shape(s) != held_state})}

    add = [arg for s in new_symbols for arg in ("--add", s)]
    grown = bench.run("evolve", "--vocab", "stable/v1.kvf", *add, "--new-version", "0.2.0", "--output", "stable/v2.kvf", "--force").json()
    # 0.3.0 also names the new order of events, blocked then failed, on every thing that had been seen.
    runs = [arg for thing in sorted({Format.thing(s) for s in known}) for arg in ("--add", f"{thing}.state.blocked {thing}.state.failed")]
    grown3 = bench.run("evolve", "--vocab", "stable/v2.kvf", *runs, "--new-version", "0.3.0", "--output", "stable/v3.kvf", "--force").json()
    tokens = {v: {t["id"]: t["symbols"] for t in json.loads(bench.read(f"stable/v{v}.kvf"))["tokens"]} for v in (1, 2, 3)}
    moved = {v: sum(1 for i, s in tokens[1].items() if tokens[v].get(i) != s) for v in (2, 3)}
    compare = bench.run("compare", "stable/v1.kvf", "stable/v3.kvf").json()
    # "Old events" are test workflows made only of names 0.1.0 knows. On some seeds the test stream has a name training lacks.
    test_groups = test.by_workflow()
    old_groups = [g for g in test_groups.values() if all(test.symbols[i] in known for i in g)]
    old_test = [test.symbols[i] for g in old_groups for i in g]
    out["old_events"] = {"workflows": len(old_groups), "events": len(old_test), "test_workflows_left_out_for_a_name_0.1.0_lacks": len(test_groups) - len(old_groups)}
    bench.write("stable/old.ev.jsonl", event_lines(old_test))
    ids = {v: bench.run("encode", "--vocab", f"stable/v{v}.kvf", "--input", "stable/old.ev.jsonl").json()["ids"] for v in (1, 2, 3)}
    out["growth"] = {
        "v2": {"tokens": grown["summary"]["tokens"], "digest": grown["summary"]["digest"], "parent": grown["summary"]["parent"], "added": len(new_symbols), "warnings": grown.get("warnings", [])},
        "v3": {"tokens": grown3["summary"]["tokens"], "digest": grown3["summary"]["digest"], "parent": grown3["summary"]["parent"], "added_runs": len(runs) // 2, "warnings": grown3.get("warnings", [])},
        "old_ids_that_moved": moved,
        "kute_compare_v1_v3": {k: compare[k] for k in ("a_tokens", "b_tokens", "shared_with_same_id", "only_in_a", "only_in_b")},
        "old_events_encode_to_the_same_ids": {"v2": ids[2] == ids[1], "v3": ids[3] == ids[1]},
        "old_events_tokens": {v: len(ids[v]) for v in ids},
    }

    # A new state and new things, met by the old vocabulary and by the grown ones.
    bench.write("stable/drift.ev.jsonl", event_lines(drift.symbols))
    strict = bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "stable/drift.ev.jsonl", "--output", "stable/no.kute", check=False)
    escaped = bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "stable/drift.ev.jsonl", "--output", "stable/esc.kute", "--unknown", "escape").json()
    bench.run("decode", "--vocab", "stable/v1.kvf", "--input", "stable/esc.kute", "--output", "stable/esc.back", "--max-units", len(drift.symbols))
    sizes = {}
    for v in (2, 3):
        done = bench.run("encode", "--vocab", f"stable/v{v}.kvf", "--input", "stable/drift.ev.jsonl", "--output", f"stable/d{v}.kute").json()
        bench.run("decode", "--vocab", f"stable/v{v}.kvf", "--input", f"stable/d{v}.kute", "--output", f"stable/d{v}.back", "--max-units", len(drift.symbols))
        sizes[f"v{v}"] = {"tokens": done["tokens"], "bytes": done["serialized_bytes"], "escaped": done["escaped_symbols"], "decodes_exactly": bench.read(f"stable/d{v}.back") == bench.read("stable/drift.ev.jsonl")}
    # Are the runs added in 0.3.0 used where blocked is followed by failed?
    places = sum(1 for g in drift.by_workflow().values() for a, b in zip(g, g[1:]) if drift.records[a]["state"] == "blocked" and drift.records[b]["state"] == "failed"
                 and drift.records[a]["thing"] not in out["new_symbols"]["new_things"])
    thing = sorted(Format.thing(s) for s in known)[0]
    bench.write("stable/pair.ev.jsonl", event_lines([f"{thing}.state.blocked", f"{thing}.state.failed"]))
    alone = len(bench.run("encode", "--vocab", "stable/v3.kvf", "--input", "stable/pair.ev.jsonl").json()["ids"])
    out["added_runs"] = {"places_in_the_changed_stream": places, "tokens_saved": sizes["v2"]["tokens"] - sizes["v3"]["tokens"], "the_pair_alone_is_one_token": alone == 1}
    out["new_events"] = {
        "v1_strict": {"refused": strict.code != 0 and not (bench.work / "stable/no.kute").exists(), "says": strict.said()},
        "v1_escape": {"tokens": escaped["tokens"], "bytes": escaped["serialized_bytes"], "escaped": escaped["escaped_symbols"], "decodes_exactly": bench.read("stable/esc.back") == bench.read("stable/drift.ev.jsonl")},
        **sizes,
        "new_agents": "a31 to a35 appear in the drift stream and change no vocabulary: the agent is not part of the symbol. They live in the events container, which learns nothing.",
    }

    # Validate, digest, the two file forms.
    checked = bench.run("validate", "stable/v1.kvf").json()
    compact = bench.run("convert", "--input", "stable/v1.kvf", "--output", "stable/v1.kvfb", "--force").json()
    bench.run("convert", "--input", "stable/v1.kvfb", "--output", "stable/v1.again.kvf", "--force")
    out["validate"] = {"vectors": checked["vectors"], "passed": checked["passed"], "failures": len(checked["failures"]), "digest": checked["digest"],
                       "compact_form_bytes": compact["output"]["bytes"], "compact_form_same_digest": compact["identical"] and compact["digest"] == checked["digest"],
                       "text_form_again_same_bytes": bench.read("stable/v1.again.kvf") == bench.read("stable/v1.kvf")}

    # Signing, with two throwaway keys. They are deleted whether or not a step below fails.
    keys = {}
    try:
        for who in ("publisher", "stranger"):
            (bench.work / f"stable/{who}.pem").unlink(missing_ok=True)
            keys[who] = bench.run("keygen", "--output", f"stable/{who}.pem").json()["public_key"]
        signed = bench.run("sign", "--vocab", "stable/v2.kvf", "--key", "stable/publisher.pem", "--output", "stable/v2.signed.kvf", "--force").json()
    finally:
        for who in ("publisher", "stranger"):
            (bench.work / f"stable/{who}.pem").unlink(missing_ok=True)
    verify = lambda vocab, key: bench.run("verify", "--vocab", vocab, "--trusted-key", keys[key], check=False)
    # A signature lifted from 0.2.0 and placed on 0.3.0.
    lifted = json.loads(bench.read("stable/v3.kvf"))
    lifted["integrity"]["signatures"] = json.loads(bench.read("stable/v2.signed.kvf"))["integrity"]["signatures"]
    bench.write("stable/v3.lifted.kvf", json.dumps(lifted).encode())
    moved_sig = verify("stable/v3.lifted.kvf", "publisher")
    # One symbol renamed inside the signed file. Both the signature check and the digest check must refuse it.
    altered = bench.read("stable/v2.signed.kvf").replace(b"state.succeeded", b"state.succeedes", 1)
    bench.write("stable/v2.altered.kvf", altered)
    altered_verify = verify("stable/v2.altered.kvf", "publisher")
    altered_validate = bench.run("validate", "stable/v2.altered.kvf", check=False)
    bench.run("convert", "--input", "stable/v2.signed.kvf", "--output", "stable/v2.signed.kvfb", "--force")
    out["signing"] = {
        "digest_unchanged_by_signing": signed["digest_unchanged"] and signed["digest"] == grown["summary"]["digest"],
        "signature_adds_bytes": bench.size("stable/v2.signed.kvf") - bench.size("stable/v2.kvf"),
        "verifies_with_the_signer's_key": verify("stable/v2.signed.kvf", "publisher").code == 0,
        "compact_form_still_verifies": verify("stable/v2.signed.kvfb", "publisher").code == 0,
        "refused_with_another_key": verify("stable/v2.signed.kvf", "stranger").code != 0,
        "unsigned_file_refused": verify("stable/v2.kvf", "publisher").code != 0,
        "signature_moved_to_another_vocabulary_refused": moved_sig.code != 0,
        "altered_signed_file_refused_by_verify": {"refused": altered_verify.code != 0, "says": altered_verify.said()},
        "altered_signed_file_refused_by_validate": {"refused": altered_validate.code != 0, "says": altered_validate.said()},
    }
    out["signing"]["keys_deleted"] = not any(bench.work.rglob("*.pem"))

    # What the decoders refuse.
    bench.write("stable/old.jsonl", b"".join(line + b"\n" for line in test.lines[:400]))
    # Every decode here is given a limit, as a reader of untrusted input should: ten times what the good container holds.
    limit = ["--max-units", 10 * len(old_test)]
    bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "stable/old.ev.jsonl", "--output", "stable/good.kute")
    bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "stable/old.ev.jsonl", "--output", "stable/good.c.kute", "--compress")
    bench.run("events", "pack", "stable/old.jsonl", "--output", "stable/good.kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow")
    good, good_c, kev = bench.read("stable/good.kute"), bench.read("stable/good.c.kute"), bench.read("stable/good.kev")
    bench.run("events", "stream", "pack", "stable/old.jsonl", "--output", "stable/good.kes", "--time-field", "t", "--frame-events", 10)
    bench.run("events", "stream", "pack", "stable/old.jsonl", "--output", "stable/other.kes", "--frame-events", 10)
    kes = bench.read("stable/good.kes")
    kes_start, kes_frames = stream_frames(kes)
    if stream_resealed(kes_start, kes_frames) != kes:
        raise SystemExit("this script's reading of the stream format differs from the program's")
    foreign_frames = stream_frames(bench.read("stable/other.kes"))[1]
    good_records = bench.read("stable/old.jsonl")
    swapped = kes_frames[:5] + [kes_frames[6], kes_frames[5]] + kes_frames[7:]
    events_in_good = len(old_test)
    good_events = bench.read("stable/old.ev.jsonl")
    # Same id and version as 0.1.0, other content.
    bench.write("stable/reversed.ev.jsonl", event_lines(old_train[::-1]))
    other = bench.run("train", "--input", "stable/reversed.ev.jsonl", "--id", "example:ui:events", "--algorithm", "sequence-bpe", "--adapter", "jsonl-events", "--adapter-option", "field=event",
                      "--vocab-size", STABLE_VOCAB, "--output", "stable/other.kvf", "--force").json()
    flip = lambda data, at, mask=0x55: data[:at] + bytes([data[at] ^ mask]) + data[at + 1:]
    # The last id changed to another id the vocabulary has: 1 or 2 in its last byte keeps it under 512.
    check = kute_check(good)
    ids_end = len(good) - check
    other_id = good[:ids_end - 1] + bytes([2 if good[ids_end - 1] == 1 else 1]) + good[ids_end:]
    body = kute_ids_start(good)

    def header(data, **change):
        """The same container with fields of its JSON header rewritten. The header is plain text; nothing signs it."""
        length = int.from_bytes(data[5:9], "little")
        fields = {**json.loads(data[9:9 + length]), **change}
        text = json.dumps(fields, separators=(",", ":")).encode()
        return data[:5] + len(text).to_bytes(4, "little") + text, data[9 + length:]

    relabelled = b"".join(header(good, vocabulary_digest=other["summary"]["digest"]))
    # A compressed container that claims many copies of the longest token: small to send, large to decode.
    longest = max(v1["tokens"], key=lambda t: len(t["symbols"]))
    head, _ = header(good_c, count=BOMB_TOKENS, id_bytes=2)
    bomb = kute_resealed(head + zlib.compress(longest["id"].to_bytes(2, "little") * BOMB_TOKENS, 9) + bytes(kute_check(good_c)))
    # Where a container has a checksum, a change made on purpose comes with the checksum worked out again: those rows say so.
    again = [
        ("tokens", "the digest rewritten to the reader's, and the checksum worked out again", kute_resealed(relabelled), "stable/other.kvf", limit),
        ("tokens", "one id changed to another valid id, and the checksum worked out again", kute_resealed(other_id), "stable/v1.kvf", limit),
    ] if check else []
    cases = [
        ("tokens", "not a container at all", b"these are not tokens\n" * 4, "stable/v1.kvf", limit),
        ("tokens", "wrong first bytes", b"KUTF" + good[4:], "stable/v1.kvf", limit),
        ("tokens", "cut short", good[:body + kute_body(good) // 2], "stable/v1.kvf", limit),
        ("tokens", "bytes added at the end", good + b"\x01\x02\x03", "stable/v1.kvf", limit),
        ("tokens", "a token id the vocabulary does not have", kute_resealed(good[:ids_end - 1] + varint(999999) + good[ids_end:]), "stable/v1.kvf", limit),
        ("tokens", "larger than the reader was told to allow (--max-units)", good, "stable/v1.kvf", ["--max-units", events_in_good // 2]),
        ("tokens", "made with an earlier version of the vocabulary", good, "stable/v2.kvf", limit),
        ("tokens", "made with other content under the same name, version and size", good, "stable/other.kvf", limit),
        ("tokens", "the same, with the digest in the header rewritten to the reader's", relabelled, "stable/other.kvf", limit),
        ("tokens", "compressed container cut short", good_c[:len(good_c) - 20], "stable/v1.kvf", limit),
        ("tokens", "compressed container with one byte changed", flip(good_c, len(good_c) - kute_check(good_c) - 12), "stable/v1.kvf", limit),
        ("tokens", "plain container with one id changed to another valid id", other_id, "stable/v1.kvf", limit),
        ("tokens", f"compressed container of {len(bomb):,} bytes that claims {BOMB_TOKENS:,} tokens, with --max-units", bomb, "stable/v1.kvf", limit),
        ("tokens", f"the same {len(bomb):,} bytes, no limit given (the default)", bomb, "stable/v1.kvf", []),
        *again,
        ("events", "not a container at all", b"these are not events\n" * 4, None, []),
        ("events", "cut short", kev[:len(kev) - 40], None, []),
        ("events", "one byte changed in a column", flip(kev, len(kev) - 30), None, []),
        ("events", "bytes added at the end", kev + b"\x00\x01", None, []),
        ("events", "larger than the reader was told to allow (--max-bytes)", kev, None, ["--max-bytes", 1000]),
        ("stream", "not a stream at all", b"these are not events\n" * 4, None, []),
        ("stream", "cut inside a frame", kes[:len(kes) - len(kes_frames[-1]) - 9], None, []),
        ("stream", "cut between two frames: the last five frames and the closing frame gone", b"".join([kes_start, *kes_frames[:-6]]), None, []),
        ("stream", "the same cut, and the reader told to allow a stream without its closing frame (--allow-open)", b"".join([kes_start, *kes_frames[:-6]]), None, ["--allow-open"]),
        ("stream", "one byte changed in a frame", flip(kes, len(kes) // 2), None, []),
        ("stream", "bytes added at the end", kes + b"\x00\x01", None, []),
        ("stream", "one frame taken out", b"".join([kes_start, *kes_frames[:5], *kes_frames[6:]]), None, []),
        ("stream", "two frames in the wrong order", b"".join([kes_start, *swapped]), None, []),
        ("stream", "two frames in the wrong order, and every checksum worked out again", stream_resealed(kes_start, swapped), None, []),
        ("stream", "the frames of a stream that has another header", b"".join([kes_start, *foreign_frames]), None, []),
        ("stream", "larger than the reader was told to allow (--max-bytes)", kes, None, ["--max-bytes", 1000]),
    ]
    refusals = []
    for number, (kind, what, data, vocab, extra) in enumerate(cases):
        name, target = f"stable/bad{number}", f"stable/bad{number}.out"
        bench.write(name, data)
        (bench.work / target).unlink(missing_ok=True)
        if kind == "tokens":
            done = bench.run("decode", "--vocab", vocab, "--input", name, "--output", target, *extra, check=False)
        elif kind == "stream":
            done = bench.run("events", "stream", "unpack", name, "--output", target, *extra, check=False)
        else:
            done = bench.run("events", "unpack", name, "--output", target, *extra, check=False)
        wrote = (bench.work / target).exists()
        row = {"reader": {"tokens": "kute decode", "stream": "kute events stream unpack"}.get(kind, "kute events unpack"), "input": what, "refused": done.code != 0 and not wrote, "wrote_output": wrote, "says": done.said()}
        if wrote:
            row["input_bytes"], row["output_bytes"] = len(data), bench.size(target)
            if kind == "stream":
                got = bench.read(target)
                row["output_is_the_original_events"] = got == good_records
                row["output_is_the_first_events_and_no_others"] = got != good_records and good_records.startswith(got)
                row["asked_for"] = "--allow-open" in extra
            elif row["output_bytes"] < 10 * len(good_events):
                row["output_is_the_original_events"] = bench.read(target) == good_events
            (bench.work / target).unlink()
        refusals.append(row)
    out["refusals"] = refusals

    # Damage, swept instead of hand-picked: one short message in each container, one bit changed at a time.
    span = slice(100, 140)
    message = event_lines([s for s in old_test[span]])
    bench.write("sweep/m.ev.jsonl", message)
    raw_message = b"".join(line + b"\n" for line in test.lines[span])
    bench.write("sweep/m.jsonl", raw_message)
    bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "sweep/m.ev.jsonl", "--output", "sweep/plain.kute")
    bench.run("encode", "--vocab", "stable/v1.kvf", "--input", "sweep/m.ev.jsonl", "--output", "sweep/packed.kute", "--compress")
    bench.run("events", "pack", "sweep/m.jsonl", "--output", "sweep/m.kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow")
    bench.run("events", "stream", "pack", "sweep/m.jsonl", "--output", "sweep/m.kes", "--time-field", "t", "--frame-events", 5)

    def spread(length, wanted):
        return sorted({round(i * (length - 1) / (wanted - 1)) for i in range(wanted)}) if length > wanted else list(range(length))

    sweeps = []

    def sweep(kind, file, good_out, places):
        data = bench.read(file)
        sweeps.append(file)
        folder = f"sweep/{len(sweeps)}"

        def trial(job):
            what, at, changed = job
            name = f"{folder}/{what[:3]}{at}"
            bench.write(name, changed)
            if kind == "stream":
                done = bench.run("events", "stream", "unpack", name, "--output", name + ".out", "--max-bytes", 10 * len(good_out), check=False)
            elif kind == "events":
                done = bench.run("events", "unpack", name, "--output", name + ".out", "--max-bytes", 10 * len(good_out), check=False)
            else:
                done = bench.run("decode", "--vocab", "stable/v1.kvf", "--input", name, "--output", name + ".out", "--max-units", 10 * (span.stop - span.start), check=False)
            target = bench.work / (name + ".out")
            got = target.read_bytes() if target.exists() else None
            if done.code != 0 and got is None:
                return what, "refused"
            if done.code != 0:
                return what, "failed but wrote output"
            return what, "accepted, output unchanged" if got == good_out else "accepted, OTHER OUTPUT"

        jobs = [("one bit changed", at, flip(data, at, 0x01)) for at in places(data)] + [("cut short", n, data[:n]) for n in spread(len(data), 8)]
        with ThreadPoolExecutor(max_workers=min(8, os.cpu_count() or 2)) as pool:
            results = list(pool.map(trial, jobs))
        counts = collections.Counter(results)
        return {"file_bytes": len(data), **{what: {verdict: n for (w, verdict), n in sorted(counts.items()) if w == what} for what in ("one bit changed", "cut short")}}

    id_bytes = lambda data: range(kute_ids_start(data), len(data) - kute_check(data))
    out["damage_sweep"] = {
        "message": f"{span.stop - span.start} events; the lowest bit of a byte is changed, one byte at a time; cuts at 8 evenly spread lengths",
        "plain token container, every id byte": sweep("tokens", "sweep/plain.kute", message, id_bytes),
        "plain token container, every fifth header byte": sweep("tokens", "sweep/plain.kute", message, lambda data: range(0, kute_ids_start(data), 5)),
        **({"plain token container, every checksum byte": sweep("tokens", "sweep/plain.kute", message, lambda data: range(len(data) - kute_check(data), len(data)))} if kute_check(bench.read("sweep/plain.kute")) else {}),
        "compressed token container, every body byte": sweep("tokens", "sweep/packed.kute", message, id_bytes),
        "events container, 64 bytes evenly spread": sweep("events", "sweep/m.kev", raw_message, lambda data: spread(len(data), 64)),
        "events stream in frames of 5 events, every byte": sweep("stream", "sweep/m.kes", raw_message, lambda data: range(len(data))),
    }
    shutil.rmtree(bench.work / "sweep")

    # Would the grown vocabulary earn its place? Informative: nothing waits on the answer.
    after = drift.symbols[truth["drift"]["first_line"] - 1:]
    step = len(after) // 20
    inputs = [bench.write(f"stable/shadow{i}.ev.jsonl", event_lines(after[i * step:(i + 1) * step])) for i in range(20)]
    out["shadow"] = {}
    for v in (2, 3):
        bench.run("convert", "--input", f"stable/v{v}.kvf", "--output", f"stable/v{v}.kvfb", "--force")
        for horizon in (1, 100):
            done = bench.run("shadow", "--parent", "stable/v1.kvf", "--candidate", f"stable/v{v}.kvfb", "--input", *inputs, "--horizon", horizon, check=False)
            try:
                said = done.json()
                out["shadow"][f"v{v}, horizon {horizon}"] = {
                    "decision": said["decision"], "reasons": said["reasons"], "parent_bytes": said["parent"]["measured"]["container_bytes"], "candidate_bytes": said["candidate"]["measured"]["container_bytes"],
                    "parent_escaped": said["parent"]["measured"]["escaped_symbols"], "candidate_escaped": said["candidate"]["measured"]["escaped_symbols"],
                    "candidate_file_bytes": said["candidate"]["file_bytes"], "break_even_horizon": said["comparison"].get("break_even_horizon"),
                    "token_ratio": said["comparison"]["token_ratio"], "net_improvement": said["comparison"]["net_improvement"]}
            except (ValueError, KeyError):
                out["shadow"][f"v{v}, horizon {horizon}"] = {"error": done.said()}
    out["shadow"]["inputs"] = "the changed half of the drift stream in 20 parts, event names only, each one message; --unknown escape; the candidate in its compact form"
    report["stable"] = out


# ---------------------------------------------------------------- exact records

def job_exact(bench, corpus, report):
    out = {}
    for name, stream in corpus.items():
        bench.write(f"exact/{name}.jsonl", stream.data)
        done = bench.run("events", "pack", f"exact/{name}.jsonl", "--output", f"exact/{name}.kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow")
        back = bench.run("events", "unpack", f"exact/{name}.kev", "--output", f"exact/{name}.back", "--max-bytes", len(stream.data))
        header = bench.run("events", "inspect", f"exact/{name}.kev").json()
        sent = bench.run("events", "stream", "pack", f"exact/{name}.jsonl", "--output", f"exact/{name}.kes", "--time-field", "t")
        read = bench.run("events", "stream", "unpack", f"exact/{name}.kes", "--output", f"exact/{name}.kes.back", "--max-bytes", len(stream.data))
        stream_row = {"stream_bytes_one_event_a_frame": bench.size(f"exact/{name}.kes"), "stream_byte_for_byte": bench.read(f"exact/{name}.kes.back") == stream.data,
                      "stream_pack_seconds": round(sent.seconds, 2), "stream_unpack_seconds": round(read.seconds, 2), "stream_pack_peak_memory_bytes": sent.peak, "container_format": header["format"]}
        out[name] = {**stream_row, "events": len(stream.lines), "bytes": len(stream.data), "sha256": sha(stream.data), "container_bytes": bench.size(f"exact/{name}.kev"),
                     "byte_for_byte": bench.read(f"exact/{name}.back") == stream.data, "header_says_byte_exact": header["byte_exact"], "header_sha256_matches": header["sha256"] == "sha256:" + sha(stream.data),
                     "pack_seconds": round(done.seconds, 2), "unpack_seconds": round(back.seconds, 2), "pack_peak_memory_bytes": done.peak,
                     "gzip_9_bytes": len(gzip.compress(stream.data, 9, mtime=0)), "zstd_19_bytes": len(zstandard.ZstdCompressor(level=19).compress(stream.data)) if zstandard else None}
    report["exact_records"] = out

    # The corpus is tidy. These inputs are not: what does the container do with each?
    first, second = corpus["test"].lines[0], corpus["test"].lines[1]
    record = json.loads(first)
    line = lambda **change: json.dumps({**record, **change}, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    loose = json.dumps(dict(reversed(list(record.items()))), ensure_ascii=False).encode()
    odd = {
        "a single event": first + b"\n",
        "an empty file": b"",
        "an empty line between two records": first + b"\n\n" + second + b"\n",
        "a line of spaces between two records": first + b"\n   \n" + second + b"\n",
        "no line break at the end": first + b"\n" + second,
        "Windows line ends": first + b"\r\n" + second + b"\r\n",
        "keys not sorted, spaces after the commas": loose + b"\n",
        "time going back": line(t=5000) + b"\n" + line(t=10) + b"\n",
        "a negative time": line(t=-5) + b"\n",
        "time 2^63 - 1": line(t=2 ** 63 - 1) + b"\n",
        "time 2^63": line(t=2 ** 63) + b"\n",
        "a time with a fraction": line(t=1.5) + b"\n",
        "a time written as text": line(t="12") + b"\n",
        "an extra field with emoji, CJK and U+2028": line(note="\U0001f600 \u6f22\u5b57 e\u0301 \u2028") + b"\n",
        "an extra field holding nested values": line(more={"a": [1, 2, {"b": None}], "c": True}) + b"\n",
        "an extra field of 100,000 characters": line(note="x" * 100000) + b"\n",
        "a number written as 0.50": first.replace(b'"t":', b'"x":0.50,"t":', 1) + b"\n",
        "the same key twice": first[:-1] + b',"t":1}\n',
        "a byte order mark at the start": b"\xef\xbb\xbf" + first + b"\n",
        "bytes that are not UTF-8": first[:-2] + b"\xff\xfe" + first[-2:] + b"\n",
    }
    rows = []
    for number, (what, data) in enumerate(odd.items()):
        base = f"exact/odd{number}"
        bench.write(base + ".jsonl", data)
        packed = bench.run("events", "pack", base + ".jsonl", "--output", base + ".kev", "--symbol-field", "state", "--time-field", "t", "--group-field", "workflow", check=False)
        row = {"input": what, "bytes": len(data), "packed": packed.code == 0}
        if packed.code != 0:
            row["verdict"], row["says"] = "refused at pack", packed.said()
        else:
            bench.run("events", "unpack", base + ".kev", "--output", base + ".back", "--max-bytes", len(data) + 1024)
            got = bench.read(base + ".back")
            header = bench.run("events", "inspect", base + ".kev").json()
            values = lambda blob: [json.loads(l) for l in blob.decode().split("\n") if l.strip()]
            row.update({"same_bytes": got == data, "same_values": values(got) == values(data), "header_says_byte_exact": header["byte_exact"]})
            if got == data:
                row["verdict"] = "exact" if header["byte_exact"] else "exact, though the header says it is not"
            elif header["byte_exact"]:
                row["verdict"] = "WRONG FLAG: the header says byte exact, the bytes differ"
            else:
                row["verdict"] = "values kept, bytes differ, and the header says so" if row["same_values"] else "VALUES CHANGED"
        rows.append(row)
    report["odd_inputs"] = rows


# ---------------------------------------------------------------- main

def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--kute", required=True, help="the kute program")
    parser.add_argument("--glyphs", required=True, help="a checkout of the glyph repository with events/")
    parser.add_argument("--work", required=True, help="folder for the corpus and scratch files, outside any repository")
    parser.add_argument("--size", default="small", choices=sorted(MESSAGES))
    parser.add_argument("--seed", type=int, help="the generator's seed; default the one its lock file names")
    parser.add_argument("--report", help="where to write the JSON report; default WORK/report-SIZE.json")
    parser.add_argument("--readme", help="also write the README made from this report")
    parser.add_argument("--build", default="", help="what the program was built from when it is not a release, in a few words; the report and the page carry it beside the version")
    args = parser.parse_args()
    started = time.perf_counter()
    work = pathlib.Path(args.work).resolve()
    inside = next((d for d in (work, *work.parents) if (d / ".git").exists()), None)
    if inside:
        # Unencrypted signing keys are written under WORK for a moment; they must never be where `git add` can see them.
        raise SystemExit(f"--work is inside a git repository ({inside.name}); choose a folder outside any repository")
    bench = Bench(args.kute, args.work)
    glyphs = pathlib.Path(args.glyphs).resolve()
    version = bench.run("--version").out.decode().strip()
    note = lambda text: print(f"[{time.perf_counter() - started:6.1f} s] {text}", file=sys.stderr, flush=True)

    # From the seed: the generator writes the corpus and says whether it is the one its lock file names.
    corpus_dir = bench.work / "corpus" / args.size
    lock = json.loads((glyphs / "events" / "corpus.lock.json").read_text(encoding="utf-8"))
    seed = lock["seed"] if args.seed is None else args.seed
    node(glyphs / "events" / "generate.mjs", "--size", args.size, "--seed", seed, "--out", corpus_dir)
    # The lock file names one seed. Another seed has nothing to be checked against.
    locked = lock["sizes"][args.size] if seed == lock["seed"] else None
    truth = json.loads((corpus_dir / "truth.json").read_text(encoding="utf-8"))
    labels = [json.loads(line) for line in (corpus_dir / "labels.jsonl").read_text(encoding="utf-8").splitlines()]
    fmt = Format(glyphs)
    corpus = {name: Stream(corpus_dir / f"{name}.jsonl") for name in ("train", "validation", "test", "drift")}
    for name, stream in corpus.items():
        if any(canon(r) != line for r, line in zip(stream.records, stream.lines)):
            raise SystemExit(f"{name}.jsonl does not read back to its own bytes in this Python")
    # The symbol rule here must be the format's own.
    node(glyphs / "events" / "symbols.mjs", corpus_dir / "test.jsonl", bench.work / "test.sym.check.jsonl")
    theirs = [json.loads(line)["event"] for line in (bench.work / "test.sym.check.jsonl").read_text(encoding="utf-8").splitlines()]
    if theirs != corpus["test"].symbols:
        raise SystemExit("this script's symbol rule differs from events/symbols.mjs")
    report = {
        "what": "KUTE on made-up interface events: pack, name, predict, keep stable. Every baseline is reported.",
        "kute": version, "build": args.build, "size": args.size, "seed": truth["seed"], "python": sys.version.split()[0], "node": node("--version").strip(),
        "not_installed": MISSING,
        "corpus": {name: {"events": len(s.lines), "bytes": len(s.data), "sha256": sha(s.data), "matches_lock": locked[f"{name}.jsonl"]["sha256"] == sha(s.data) if locked else None} for name, s in corpus.items()},
        "symbols": {"in_train": len(set(corpus["train"].symbols)), "the_format_allows": len(fmt.table)},
    }
    note(f"corpus ready: {sum(len(s.lines) for s in corpus.values())} events")

    # Vocabularies at several sizes, trained on the training symbols in two orders.
    train = corpus["train"]
    orders = {"workflow": [i for g in train.by_workflow().values() for i in g], "time": range(len(train.records))}
    vocabs = {}
    for family, indexes in orders.items():
        bench.write(f"train.{family}.ev.jsonl", event_lines([train.symbols[i] for i in indexes]))
        for v in VOCAB_SIZES:
            name = f"vocab/{family}-{v}.kvf"
            bench.path(name)
            done = bench.run("train", "--input", f"train.{family}.ev.jsonl", "--id", f"example:ui:events:{family}", "--algorithm", "sequence-bpe", "--adapter", "jsonl-events",
                             "--adapter-option", "field=event", "--vocab-size", v, "--output", name, "--force").json()
            compact = bench.run("convert", "--input", name, "--output", name + "b", "--force").json()
            vocabs[family, v] = {"file": name, "tokens": done["summary"]["tokens"], "merges": done["summary"]["merges"], "longest_token_events": done["summary"]["longest_token_units"],
                                 "kvf_bytes": bench.size(name), "kvfb_bytes": compact["output"]["bytes"], "train_seconds": round(done["train_seconds"], 3),
                                 "train_peak_memory_bytes": done["peak_memory_bytes"], "digest": done["summary"]["digest"]}
    report["vocabularies"] = {f"{family} order, {v}": {k: val for k, val in made.items() if k != "file"} for (family, v), made in vocabs.items()}
    note("vocabularies trained")

    job_exact(bench, corpus, report)
    note("exact records done")
    job_pack(bench, fmt, corpus, args.size, vocabs, report)
    note("job 1 (pack) done")
    job_name(bench, fmt, corpus, truth, vocabs, report)
    note("job 2 (name) done")
    job_predict(bench, fmt, corpus, truth, labels, report)
    note("job 3 (predict) done")
    job_stable(bench, fmt, corpus, truth, report)
    note("job 4 (stable) done")

    report["kute_commands_run"] = bench.spawns
    report["seconds"] = round(time.perf_counter() - started, 1)
    target = pathlib.Path(args.report) if args.report else bench.work / f"report-{args.size}.json"
    target.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    note(f"report written: {target.name}")
    if args.readme:
        from readme import render
        pathlib.Path(args.readme).write_text(render(json.loads(target.read_text(encoding="utf-8"))), encoding="utf-8", newline="\n")
        note("README written (without the other-runs section; see readme.py)")


if __name__ == "__main__":
    main()
