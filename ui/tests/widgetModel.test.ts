import assert from "node:assert/strict";
import { test } from "node:test";
import { acts, chart, choices, fields, first, sending, ticks, type Act, type Node } from "../src/chat/widgetModel";

/* as a Bot really sent it */
const root = { type: "Card", id: "n1", title: "Tidewater this week", confirm: { label: "Looks right", action: { type: "ok" } }, children: [
  { type: "ListView", id: "n2", children: [
    { type: "ListViewItem", id: "n3", children: [{ type: "Text", id: "n4", value: "Boat one" }, { type: "Button", id: "n5", label: "Open", onClickAction: { type: "open.boat" } }] },
    { type: "ListViewItem", id: "n6", children: [{ type: "Text", id: "n7", value: "Boat two" }, { type: "Button", id: "n8", label: "Open", onClickAction: { type: "open.boat" } }] } ] },
  { type: "Button", id: "n9", label: "Site", onClickAction: { type: "open_url", payload: { url: "https://example.com/a" } } },
  { type: "Button", id: "n10", label: "Bad", onClickAction: { type: "open_url", payload: { url: "javascript:alert(1)" } } },
  { type: "Button", id: "n11", label: "Elsewhere", onClickAction: { type: "open_thread", payload: {} } },
  { type: "Form", id: "n18", onSubmitAction: { type: "book" }, children: [
    { type: "Label", id: "n30", fieldName: "day", value: "Which day" },
    { type: "Select", id: "n19", name: "day", label: "Day", required: true, options: [{ label: "Monday", value: "mon" }, { label: "Tuesday", value: "tue" }], allowOther: true },
    { type: "DatePicker", id: "n20", name: "date", label: "Date" }, { type: "Checkbox", id: "n21", name: "remind", label: "Remind me" },
    { type: "DayPicker", id: "n23", name: "open", label: "Open on", defaultValue: "mon,fri" }, { type: "Button", id: "n22", label: "Book", submit: true } ] } ] } as unknown as Node;

test("each button is known by its ref, and only a real page opens", () => {
  const all = acts(root);
  assert.deepEqual([...all.keys()], ["n5", "n8", "n9", "n22", "confirm"]);
  assert.deepEqual([all.get("n5")!.label, all.get("n8")!.label], ["Open: Boat one", "Open: Boat two"], "two that read the same");
  assert.deepEqual([all.get("n9")!.url, all.get("n22")!.tone, all.get("n22")!.form.id, all.get("confirm")!.form.id], ["https://example.com/a", "submit", "n18", "n1"]);
});
test("a form sends what is in it, in words too, and not before it is whole", () => {
  const book = acts(root).get("n22") as Act, had = first(root);
  assert.deepEqual(had, { day: "", date: "", remind: false, open: "mon,fri" });
  const missing = sending(root, book, had, {}) as any;
  assert.deepEqual([missing.missing.name, missing.missing.label], ["day", "Which day"]);
  assert.deepEqual(sending(root, book, { ...had, day: "tue", date: "2027-01-04", remind: true }, {}), { values: { day: "tue", date: "2027-01-04", remind: true, open: "mon,fri" }, other: {}, text: "Book\nWhich day: Tuesday\nDate: 2027-01-04\nRemind me: yes\nOpen on: Mon, Fri" });
  assert.deepEqual(sending(root, book, had, { day: " Sunday " }), { values: { day: "", date: "", remind: false, open: "mon,fri" }, other: { day: "Sunday" }, text: "Book\nWhich day: Sunday\nOpen on: Mon, Fri" }, "in their own words");
  assert.deepEqual(sending(root, { ...book, tone: "cancel", label: "No" }, had, {}), { values: {}, other: {}, text: "No" });
});
test("a chart's numbers, with what is stacked added up", () => {
  const c = chart({ type: "Chart", id: "c", xAxis: { dataKey: "d" }, data: [{ d: "Mon", a: 3, b: 4 }, { d: "Tue", a: 5, b: null }, { d: "Wed", a: -2, b: 1 }], series: [{ type: "bar", dataKey: "a", stack: "s" }, { type: "bar", dataKey: "b", label: "B side", stack: "s" }] } as any)!;
  assert.deepEqual([c.x, c.rows, c.low, c.high, c.series[1].label], [["Mon", "Tue", "Wed"], [[3, 4], [5, null], [-2, 1]], -2, 7, "B side"]);
  assert.equal(chart({ type: "Chart", id: "c", data: [], series: [] } as any), null);
  assert.deepEqual([ticks(0, 140), ticks(-2, 7), ticks(0, 0.6)], [[0, 50, 100], [0, 2.5, 5], [0, 0.2, 0.4, 0.6]]);
});
test("nonsense draws nothing and breaks nothing", () => {
  const odd = { type: "Card", id: "x", children: [null, 5, { type: "Select", id: "s", name: "q", options: [null, { value: 3 }, "x"] }, { type: "Button", id: "b", label: 4, onClickAction: "no" }] } as any;
  assert.deepEqual([fields(odd).length, choices(fields(odd)[0].node), acts(odd).size], [1, [{ value: "3", label: "3" }], 0]);
  let deep: any = { type: "Text", id: "t", value: "end" };
  for (let i = 0; i < 5000; i++) deep = { type: "Box", id: "b" + i, children: [deep] };
  assert.equal(acts(deep).size, 0);
});
