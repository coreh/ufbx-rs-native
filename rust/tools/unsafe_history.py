#!/usr/bin/env python3
"""Plot `unsafe fn`, `unsafe {` and unsafe line counts over the branch history.

Walks the first-parent history of a branch, counts unsafe markers in the Rust
sources at every commit (read from the commit's tree — no checkouts), and emits a CSV plus a dependency-free SVG line chart.

Counting rules:
  * `unsafe fn`  — occurrences of `unsafe fn` / `unsafe extern "C" fn`
                   (fn-level obligations: caller must uphold a contract).
  * `unsafe {`   — occurrences of `unsafe {` blocks (op-level obligations:
                   body vouches locally).
  * unsafe lines — source lines covered by at least one `unsafe {` block, from
                   the opening `unsafe` to the closing brace. Blank and
                   comment-only lines are skipped and nested blocks count once.
                   Bodies of `unsafe fn` do not count by themselves. Unlike the
                   block count, this does not go up when a long block is split.
  * `//` line comments are stripped before counting, so SAFETY prose that
    mentions `unsafe { }` is not counted. Block comments are not handled
    (the codebase convention is `//`).
  * Generated files (generated.rs, generated_views.rs) are counted by
    default; pass --exclude-generated to plot only the hand-written trend.
  * The capi surface (capi.rs) is EXCLUDED by default — it is `unsafe extern
    "C"` by nature and never trends down; pass --include-capi to count it.
  * Test code is EXCLUDED by default: the `tests/` directory by path, and
    in-file test modules by the crate convention that a column-0
    `#[cfg(test)]` attribute introduces the test tail of the file (first such
    line through end-of-file). Pass --include-tests to count test bodies.

Usage:
  python3 rust/tools/unsafe_history.py                # CSV + SVG next to repo root
  python3 rust/tools/unsafe_history.py --branch main --step 5 -o /tmp/hist
  python3 rust/tools/unsafe_history.py --include-capi --include-tests
"""

import argparse
import datetime
import os
import re
import subprocess
import sys

# The ABI string is optional: literals are blanked before matching.
UNSAFE_FN = re.compile(r'\bunsafe\s+(?:extern\s+(?:"C"\s+)?)?fn\b')
UNSAFE_BLOCK = re.compile(r"\bunsafe\s*\{")
# Comments and literals, blanked before matching so their braces and any
# `unsafe` in prose are ignored. A lifetime (`'a`) is not a char literal.
LITERAL = re.compile(
    r"""//[^\n]*|b?r(?P<h>#*)".*?"(?P=h)|b?"(?:\\.|[^"\\])*"|b?'(?:\\[^\n]+?|[^'\\\n])'""",
    re.S,
)

DEFAULT_EXCLUDE = ("generated.rs", "generated_views.rs")
CFG_TEST = re.compile(r"^#\[cfg\(test\)\]", re.M)


def git(repo, *args, check=True):
    r = subprocess.run(
        ["git", "-C", repo, *args], capture_output=True, text=True, errors="replace"
    )
    if check and r.returncode not in (0, 1):  # git grep exits 1 on no matches
        sys.exit(f"git {' '.join(args[:3])}... failed: {r.stderr.strip()}")
    return r.stdout


def read_blobs(repo, oids):
    # Contents of many blobs through one `git cat-file --batch`.
    r = subprocess.run(["git", "-C", repo, "cat-file", "--batch"],
                       input="".join(o + "\n" for o in oids).encode(), capture_output=True)
    if r.returncode != 0:
        sys.exit(f"git cat-file failed: {r.stderr.decode().strip()}")
    blobs, pos = {}, 0
    for oid in oids:
        end = r.stdout.index(b"\n", pos)
        size = int(r.stdout[pos:end].split()[2])
        blobs[oid] = r.stdout[end + 1:end + 1 + size].decode(errors="replace")
        pos = end + 1 + size + 1
    return blobs


def count_text(text, include_tests):
    # Returns (unsafe fns, unsafe blocks, unsafe lines) of one source file.
    if not include_tests:
        # Crate convention: test modules close out the file.
        tail = CFG_TEST.search(text)
        if tail:
            text = text[:tail.start()]
    text = LITERAL.sub(lambda m: re.sub(r"[^\n]", " ", m[0]), text)
    lines = text.split("\n")
    covered = set()
    n_block = 0
    for m in UNSAFE_BLOCK.finditer(text):
        n_block += 1
        depth, end = 1, m.end()
        while depth and end < len(text):
            depth += {"{": 1, "}": -1}.get(text[end], 0)
            end += 1
        first = text.count("\n", 0, m.start())
        covered.update(range(first, first + text.count("\n", m.start(), end) + 1))
    n_line = sum(1 for i in covered if lines[i].strip())
    return len(UNSAFE_FN.findall(text)), n_block, n_line


def count_at(repo, rev, pathspec, exclude, include_tests, cache):
    # `cache` maps a blob id to its counts: most files do not change between two
    # sampled commits.
    oids = []
    for line in git(repo, "ls-tree", "-r", rev, "--", pathspec).splitlines():
        meta, path = line.split("\t", 1)
        if not path.endswith(".rs") or os.path.basename(path) in exclude:
            continue
        if not include_tests and ("/tests/" in path or path.startswith("tests/")):
            continue
        oids.append(meta.split()[2])
    missing = sorted(set(oids) - cache.keys())
    if missing:
        for oid, text in read_blobs(repo, missing).items():
            cache[oid] = count_text(text, include_tests)
    return tuple(sum(cache[oid][k] for oid in oids) for k in range(3))


def svg_chart(rows, out_path, title):
    # rows: list of (index, short_hash, date_iso, n_fn, n_block, n_line)
    W, H = 1000, 520
    ML, MR, MT, MB = 64, 24, 44, 56  # margins
    pw, ph = W - ML - MR, H - MT - MB
    n = len(rows)
    ymax = max(1, max(max(r[3:6]) for r in rows))
    # round the y ceiling up to a friendly step
    step = max(1, 10 ** (len(str(ymax)) - 1) // 2)
    ymax = ((ymax // step) + 1) * step

    def x(i):
        return ML + (pw * i / max(1, n - 1))

    def y(v):
        return MT + ph - (ph * v / ymax)

    def polyline(idx, color):
        pts = " ".join(f"{x(i):.1f},{y(r[idx]):.1f}" for i, r in enumerate(rows))
        return (
            f'<polyline fill="none" stroke="{color}" stroke-width="2" '
            f'points="{pts}"/>'
        )

    # y grid lines
    grid = []
    for gv in range(0, ymax + 1, step):
        gy = y(gv)
        grid.append(
            f'<line x1="{ML}" y1="{gy:.1f}" x2="{W - MR}" y2="{gy:.1f}" '
            f'stroke="#ddd" stroke-width="1"/>'
            f'<text x="{ML - 8}" y="{gy + 4:.1f}" text-anchor="end" '
            f'font-size="12" fill="#666">{gv}</text>'
        )
    # x ticks: ~8 date labels
    ticks = []
    for i in range(0, n, max(1, n // 8)):
        tx = x(i)
        ticks.append(
            f'<line x1="{tx:.1f}" y1="{MT + ph}" x2="{tx:.1f}" y2="{MT + ph + 5}" '
            f'stroke="#999"/>'
            f'<text x="{tx:.1f}" y="{MT + ph + 20}" text-anchor="middle" '
            f'font-size="11" fill="#666">{rows[i][2]}</text>'
        )

    fn_color, blk_color, line_color = "#c0392b", "#2c6fbb", "#7f8c3a"
    last = rows[-1]
    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}"
     viewBox="0 0 {W} {H}" font-family="system-ui, sans-serif">
  <rect width="{W}" height="{H}" fill="white"/>
  <text x="{ML}" y="24" font-size="16" fill="#222">{title}</text>
  <text x="{W - MR}" y="24" font-size="12" fill="#666" text-anchor="end">
    {n} commits, latest {last[1]} ({last[2]})</text>
  {''.join(grid)}
  {''.join(ticks)}
  {polyline(3, fn_color)}
  {polyline(4, blk_color)}
  {polyline(5, line_color)}
  <rect x="{ML}" y="{MT - 10}" width="12" height="3" fill="{fn_color}"/>
  <text x="{ML + 18}" y="{MT - 5}" font-size="12" fill="#222">unsafe fn ({last[3]})</text>
  <rect x="{ML + 140}" y="{MT - 10}" width="12" height="3" fill="{blk_color}"/>
  <text x="{ML + 158}" y="{MT - 5}" font-size="12" fill="#222">unsafe {{ }} ({last[4]})</text>
  <rect x="{ML + 290}" y="{MT - 10}" width="12" height="3" fill="{line_color}"/>
  <text x="{ML + 308}" y="{MT - 5}" font-size="12" fill="#222">lines in unsafe {{ }} ({last[5]})</text>
</svg>
"""
    with open(out_path, "w") as f:
        f.write(svg)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--repo", default=os.path.join(os.path.dirname(__file__), "..", ".."))
    ap.add_argument("--branch", default="HEAD")
    ap.add_argument("--pathspec", default="rust/ufbx/src", help="tree prefix to count")
    ap.add_argument("--step", type=int, default=1, help="sample every Nth commit")
    ap.add_argument("--exclude-generated", action="store_true")
    ap.add_argument("--include-capi", action="store_true",
                    help="count capi.rs (excluded by default: unsafe extern by nature)")
    ap.add_argument("--include-tests", action="store_true",
                    help="count test code (tests/ dir + in-file #[cfg(test)] tails)")
    ap.add_argument("-o", "--out", default="unsafe_history", help="output basename")
    args = ap.parse_args()
    repo = os.path.realpath(args.repo)
    exclude = DEFAULT_EXCLUDE if args.exclude_generated else ()
    if not args.include_capi:
        exclude = exclude + ("capi.rs",)

    revs = git(
        repo, "rev-list", "--first-parent", "--reverse",
        "--format=%h %cs", "--no-commit-header", args.branch, "--", args.pathspec,
    ).split("\n")
    revs = [r.split() for r in revs if r.strip()]
    sampled = revs[:: args.step]
    if sampled[-1] != revs[-1]:
        sampled.append(revs[-1])  # always include the tip

    rows = []
    cache = {}
    t0 = datetime.datetime.now()
    for i, (short, date) in enumerate(sampled):
        counts = count_at(repo, short, args.pathspec, exclude, args.include_tests, cache)
        rows.append((i, short, date, *counts))
        if i % 50 == 0:
            el = (datetime.datetime.now() - t0).total_seconds()
            print(f"  {i}/{len(sampled)} ({el:.0f}s)", file=sys.stderr)

    csv_path = args.out + ".csv"
    with open(csv_path, "w") as f:
        f.write("index,commit,date,unsafe_fn,unsafe_block,unsafe_line\n")
        for r in rows:
            f.write(",".join(map(str, r)) + "\n")

    excluded = []
    if args.exclude_generated:
        excluded.append("generated")
    if not args.include_capi:
        excluded.append("capi")
    if not args.include_tests:
        excluded.append("tests")
    suffix = f" (excluding {', '.join(excluded)})" if excluded else ""
    svg_path = args.out + ".svg"
    svg_chart(rows, svg_path, f"unsafe markers in {args.pathspec}{suffix}")
    print(f"wrote {csv_path} and {svg_path} ({len(rows)} samples)")


if __name__ == "__main__":
    main()
