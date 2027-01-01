// Run the standalone illustration's transitions and button bindings without a browser.
import {readFileSync} from "node:fs";
import {runInNewContext} from "node:vm";
import assert from "node:assert/strict";

const html = readFileSync(new URL("last-block.html", import.meta.url), "utf8");
const items = new Map();
for (const [, id] of html.matchAll(/ id="([^"]+)"/g)) {
    assert(!items.has(id));
    items.set(id, {setAttribute(k, v) { this[k] = v; }});
}
const element = id => items.get(id);
const script = html.split("<script>")[1].split("</script>")[0];
const {start, step, ready} = runInNewContext(script + "\n({start, step, ready})",
    {document: {getElementById: element}});

const click = id => {
    const button = element(id);
    assert(!button.disabled && !button.hidden);
    button.onclick();
};
click("left");
assert(element("left").disabled);
assert.match(element("code").textContent, /let module = entry.ret/);
click("two");
click("left");
click("lose");
assert(element("right").disabled);
assert.match(element("status").textContent, /still needs/);
click("resume");
click("right");
assert.match(element("status").textContent, /Both bodies/);
click("reset");
click("right");
click("left");
assert.match(element("status").textContent, /Both bodies/);

const seen = new Set();
const pending = [start(true), start(false)];
while (pending.length) {
    const s = pending.pop();
    const id = [s.split,s.a,s.b].join("/");
    if (seen.has(id)) continue;
    seen.add(id);
    assert.equal(ready(s), s.a && (s.b === "closed" || s.b === "absent"));
    for (const action of ["left","right","lose","resume"]) {
        const t = step(s, action);
        if (s.a) assert(t.a);
        if (s.b === "closed") assert.equal(t.b, "closed");
        if (s.b === "waiting" && action !== "resume") assert.equal(t.b, "waiting");
        if (ready(s)) assert.equal(t,s);
        pending.push(t);
    }
}
assert.equal(seen.size, 8);
console.log("Walkthrough button sequences and reachable states passed");
