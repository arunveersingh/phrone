#!/usr/bin/env python3
"""Render backlog/backlog.yaml to BOARD.html (auto-refreshes every 20 s). Run after every backlog change."""
import html, sys, datetime, pathlib, yaml
root = pathlib.Path(__file__).resolve().parent.parent
d = yaml.safe_load((root / "backlog/backlog.yaml").read_text())
items = d.get("items") or []
done_ids = {x["id"] for x in d.get("done") or []} | {i["id"] for i in items if i.get("status") == "done"}
E = lambda s: html.escape(str(s))
def deps_ok(i): return all(x in done_ids for x in i.get("depends") or [])
now = d.get("now")
ready = [i for i in items if i.get("status") == "ready" and deps_ok(i)]
waiting = [i for i in items if i.get("status") in ("ready", "blocked") and not deps_ok(i)]
needs = d.get("needs_you") or []
needs_items = [i for i in items if i.get("status") == "needs_you"]
done = (d.get("done") or [])[::-1]
log = (d.get("log") or [])[-15:][::-1]
health = d.get("health") or {}
def card(i, extra=""):
    dep = ", ".join(i.get("depends") or []) or "none"
    return f'<div class="c"><div class="h"><b>{E(i["id"])}</b><span class="wp">{E(i.get("wp",""))}</span></div><div>{E(i["title"])}</div><div class="m">spec: {E(i.get("spec",""))} · after: {E(dep)}</div>{extra}</div>'
now_html = '<div class="c now"><div class="h"><b>idle</b></div><div>The runner is not working on anything. Start it: <code>/loop /run-backlog</code></div></div>'
if now:
    now_html = f'''<div class="c now"><div class="h"><b>{E(now.get("id"))}</b><span class="wp">{E(now.get("step",""))}</span></div>
<div>{E(now.get("title",""))}</div><div class="m">tests green: {E(now.get("tests","–"))} · round {E(now.get("round","–"))} · since {E(now.get("since","–"))}</div>
<div class="m">{E(now.get("note",""))}</div></div>'''
needs_html = "".join(f'<div class="c you"><div class="h"><b>{E(n["id"])}</b><span class="wp">blocks: {E(", ".join(n.get("blocks") or []) or "nothing")}</span></div><div>{E(n["title"])}</div><div class="m">{E(n.get("ask",""))}</div></div>' for n in needs) or '<div class="m">Nothing. The runner is not waiting on you.</div>'
hl = " · ".join(f"{E(k)}: <b>{E(v)}</b>" for k, v in health.items()) or "no CI run yet"
ts = datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
page = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="refresh" content="20"><title>Phrone Build Board</title>
<style>
:root{{--bg:#f7f7f5;--s:#fff;--s2:#f0efeb;--t:#1c1c1a;--mu:#6b6a63;--b:#dcdad2;--ac:#4b47c9;--te:#0f7c72;--am:#a15c00;--amS:#fbefdc;--gr:#2f7d32;--acS:#e9e8fb}}
@media (prefers-color-scheme:dark){{:root{{--bg:#131312;--s:#1c1c1a;--s2:#26261f;--t:#ecebe6;--mu:#a3a29b;--b:#3a3934;--ac:#a19eff;--te:#5cc8bb;--am:#f0b45a;--amS:#3a2a12;--gr:#81c784;--acS:#2a2950}}}}
*{{box-sizing:border-box}}body{{margin:0;background:var(--bg);color:var(--t);font:14px/1.5 Inter,system-ui,sans-serif}}
main{{max-width:1240px;margin:0 auto;padding:20px 16px 60px}}h1{{font-size:22px;margin:0 0 4px}}.sub{{color:var(--mu);font-size:13px}}
.grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(270px,1fr));gap:14px;margin-top:16px}}
.col h2{{font-size:12px;text-transform:uppercase;letter-spacing:.08em;color:var(--mu);margin:0 0 8px}}
.c{{background:var(--s);border:1px solid var(--b);border-radius:10px;padding:10px 12px;margin-bottom:8px}}
.c .h{{display:flex;justify-content:space-between;gap:8px}}.wp{{font-size:11px;color:var(--mu);font-family:ui-monospace,monospace}}
.m{{color:var(--mu);font-size:12px;margin-top:4px}}.now{{border-left:4px solid var(--ac);background:var(--acS)}}.you{{border-left:4px solid var(--am);background:var(--amS)}}
.done{{border-left:4px solid var(--gr)}}code{{font-family:ui-monospace,monospace;font-size:12px}}.health{{margin-top:10px;font-size:13px}}
</style></head><body><main>
<h1>Phrone build board</h1><div class="sub">Rendered {ts} from backlog/backlog.yaml · refreshes every 20 s · {len(done_ids)} done · {len(ready)} ready · {len(waiting)} waiting on dependencies</div>
<div class="health">Last CI: {hl}</div>
<div class="grid">
<div class="col"><h2>Now</h2>{now_html}<h2 style="margin-top:14px">Needs you</h2>{needs_html}{"".join(card(i) for i in needs_items)}</div>
<div class="col"><h2>Next (ready)</h2>{"".join(card(i) for i in ready) or '<div class="m">Nothing ready.</div>'}</div>
<div class="col"><h2>Backlog (waiting on dependencies)</h2>{"".join(card(i) for i in waiting) or '<div class="m">Empty.</div>'}</div>
<div class="col"><h2>Done</h2>{"".join(f'<div class="c done"><div class="h"><b>{E(x["id"])}</b><span class="wp">{E(x.get("commit",""))}</span></div><div>{E(x.get("title",""))}</div><div class="m">{E(x.get("when",""))}</div></div>' for x in done) or '<div class="m">Nothing yet.</div>'}
<h2 style="margin-top:14px">Recent activity</h2>{"".join(f'<div class="m">{E(l)}</div>' for l in log) or '<div class="m">No activity yet.</div>'}</div>
</div></main></body></html>'''
(root / "BOARD.html").write_text(page)
print("BOARD.html updated")
