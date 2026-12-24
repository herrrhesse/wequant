// Run with `npm test`. What is said of the kept versions, made up here: the words for every case, from the backend's
// answer alone (role-versions.spec.ts has the page).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { DataStatus, KeptVersion, KeptVersions, RolledBackFrom, VersionChanged } from "../api/types.gen";
import type { Role } from "../api/versionRoles";
import { actionsOf, aloneText, backText, damagedText, doneText, errorsSeen, forErrors, inOrder, noReliable, question, sentencesOf, tagsOf } from "./versionWords.ts";

process.env.TZ = "Asia/Shanghai";

const version = (id: number, roles: Role[], more: Partial<KeptVersion> = {}): KeptVersion => ({
  id, name: `2026122${id}.1`, roles, readable: true, hint: null, reliable_by: roles.includes("reliable") ? "auto" : null, first_date: "2023-01-03", last_trade_date: `2026-12-2${id}`,
  scope_label: "沪深300", stock_count: 1358, reason_code: null, reason_params: null, reason: "每日更新", created_at: "2026-12-20T10:00:00Z",
  full_at: roles.includes("candidate") ? "2026-12-29T17:00:00Z" : null, ruled_out: null, ...more,
});
const list = (versions: KeptVersion[], more: Partial<KeptVersions> = {}): KeptVersions => ({ state: "s", versions, rolled_back_from: null, no_candidate: null, ...more });
const would = (more: Partial<VersionChanged> = {}): VersionChanged => ({ removed: [], removed_by_next_version: [], next_update_from: "2026-12-28", reliable_after: null, candidate_after: null, built_on_it: [], ...more });
/** What a version whose record does not read is known by. */
const UNKNOWN = { readable: false, name: null, first_date: null, last_trade_date: null, scope_label: null, stock_count: null, reason: null, created_at: null };
const NEXT = "下次更新、补历史或扩大范围以后";
const words = (v: KeptVersion, all: KeptVersions) => [tagsOf(v, all).map((t) => t.text), sentencesOf(v, all), actionsOf(v, all).map((a) => a.label)];

const now = version(5, ["current"]);
const before = version(4, ["previous"]);
const watched = version(3, ["candidate"]);
const good = version(1, ["reliable"]);
const four = list([good, watched, before, now]);

test("each role has its words, and its day is the user's own", () => {
  assert.deepEqual(inOrder(four.versions).map((v) => v.id), [5, 4, 3, 1]);
  assert.deepEqual(words(now, four), [["正在使用"], ["选股、个股和今日页都用这一版。"], ["标为可靠"]]);
  assert.deepEqual(words(before, four), [["上一版"], ["最近一次更新、补历史或扩大范围之前的数据。下次再有新的一版，它就让位。"], ["退回到这一版", "标为可靠", "标为有问题"]]);
  // 17:00 UTC is the next day in Shanghai.
  assert.deepEqual(words(watched, four), [["观察中"], ["检查过，没有发现错误。2026-12-30 满 7 天，之后第一次更新时还没有问题，就成为可靠版。"], ["退回到这一版", "标为可靠", "标为有问题"]]);
  assert.deepEqual(words(good, four), [["可靠版"], ["观察满 7 天，没有发现错误。以后有更新的一版观察满 7 天，就自动换成那一版。"], ["退回到这一版", "一直留着它", "标为有问题"]]);
});

test("a version with two roles is said to be both, and not that it goes", () => {
  const both = version(4, ["previous", "candidate"]);
  assert.deepEqual(words(both, list([good, both, now])).slice(0, 2), [
    ["上一版", "观察中"],
    ["最近一次更新、补历史或扩大范围之前的数据。", "检查过，没有发现错误。2026-12-30 满 7 天，之后第一次更新时还没有问题，就成为可靠版。"],
  ]);
  const used = version(1, ["current", "reliable"]);
  assert.deepEqual(words(used, list([used, before], { rolled_back_from: 4 }))[0], ["正在使用", "可靠版"]);
});

test("the version left by going back says so, and that it goes unless it is the reliable one; while the user's reliable one is kept no other takes over", () => {
  const back = list([good, version(3, ["current", "candidate"]), version(5, ["previous"])], { rolled_back_from: 5 });
  assert.deepEqual(words(back.versions[2]!, back), [["退回前的那一版"], [`你退回之前用的就是它。${NEXT}，它会删掉。`], ["回到这一版", "标为可靠", "标为有问题"]]);
  const kept = list([version(3, ["current", "candidate"]), version(5, ["previous", "reliable"], { reliable_by: "user" })], { rolled_back_from: 5 });
  assert.deepEqual(words(kept.versions[1]!, kept), [["退回前的那一版", "可靠版 · 你标的"], ["你退回之前用的就是它。", "你标的，会一直留着，直到你取消。在这之前不会自动换。"], ["回到这一版", "取消可靠标记", "标为有问题"]]);
  assert.deepEqual(sentencesOf(kept.versions[0]!, kept)[1], "检查过，没有发现错误。你标了可靠版，所以它先不接替。");
});

test("why a kept version is not chosen by itself: a tag for what is wrong with it, none for having gone back", () => {
  const out = (ruled_out: KeptVersion["ruled_out"], roles: Role[] = ["previous"]) => words(version(4, roles, { ruled_out }), four);
  assert.deepEqual(out("marked_bad"), [["上一版", "有问题 · 你标的"], [sentencesOf(before, four)[0], "不会自动当可靠版。标错了，可以再把它标为可靠。"], ["退回到这一版", "标为可靠"]]);
  const error = "后来更新或补历史时发现了新的数据错误，日期不晚于这一版的最后一天";
  assert.deepEqual(out("error_issue").slice(0, 2), [["上一版", "发现错误"], [sentencesOf(before, four)[0], `${error}，所以它不会自动当可靠版。`]]);
  assert.deepEqual(out("error_issue", ["reliable"])[1]!.at(-1), `${error}。`);
  assert.deepEqual(out("rolled_back").slice(0, 2), [["上一版"], [sentencesOf(before, four)[0], "你退回过比它更早的一版，所以它不会自动当可靠版。"]]);
  assert.equal(out("rolled_back", ["reliable"])[1]!.length, 1);
});

test("a version that does not read says when it goes, and can only lose the user's mark; of one in use that does not, only going back is left", () => {
  const bad = (roles: Role[], more: Partial<KeptVersion> = {}) => version(2, roles, { readable: false, name: null, hint: "〔后端〕读不出来。", ...more });
  const said = (v: KeptVersion) => words(v, list([v, now]));
  assert.deepEqual(said(bad(["previous"])), [["上一版", "读不出来"], ["〔后端〕读不出来。", `${NEXT}，它就不再保留。`], []]);
  assert.deepEqual(said(bad(["reliable"])).slice(1), [["〔后端〕读不出来。", "观察中的那一版满 7 天以后会接替它。"], []]);
  assert.deepEqual(said(bad(["reliable"], { reliable_by: "user" })).slice(1), [["〔后端〕读不出来。", "取消标记以后，它就不再保留。"], ["取消可靠标记"]]);
  assert.deepEqual(said(bad(["candidate"])).slice(1), [["〔后端〕读不出来。", "如果是文件坏了，下次更新时会另选一版来观察。"], []]);
  const used = version(5, ["current"], { readable: false });
  const broken = list([good, before, used]);
  assert.match(sentencesOf(used, broken)[1]!, /^也可能只是暂时读不到.*还是不行，就退回到下面的一版。$/);
  assert.match(sentencesOf(used, list([used]))[1]!, /可以先关掉 WeQuant 再打开看看。$/);
  assert.deepEqual(broken.versions.map((v) => actionsOf(v, broken).map((a) => a.label)), [["退回到这一版"], ["退回到这一版"], []]);
  // Neither reads: the mark stays too, until there are data in use that do.
  const marked = bad(["reliable"], { reliable_by: "user" });
  assert.deepEqual(actionsOf(marked, list([marked, used])), []);
});

test("why there is no reliable version: one reason, and only then", () => {
  assert.equal(noReliable(four), "");
  assert.equal(noReliable(list([now], { no_candidate: "new_errors", versions: [good, now] })), "");
  assert.equal(noReliable(list([watched, now])), "还没有可靠版：20261223.1 到 2026-12-30 满 7 天。");
  assert.equal(noReliable(list([{ ...watched, readable: false }, now])), "还没有可靠版：在观察的那一版读不出来。");
  const why = (code: KeptVersions["no_candidate"], all = [before, now]) => noReliable(list(all, { no_candidate: code }));
  assert.equal(why("new_errors"), "还没有可靠版，也没有在观察的：正在使用的这一版有新的数据错误。下一次没有新错误的更新会开始观察。");
  assert.equal(why("first_build_errors", [now]), "还没有可靠版，也没有在观察的：第一次建库的数据里有错误。下一次没有新错误的更新会开始观察。");
  assert.equal(why("check_failed"), "还没有可靠版，也没有在观察的：正在使用的这一版检查时发现文件有错。可以退回到别的一版。");
  assert.equal(why("check_failed", [now]), "还没有可靠版，也没有在观察的：正在使用的这一版检查时发现文件有错。");
  assert.equal(why("not_checked"), "还没有可靠版：正在使用的这一版还没有检查完，下次更新时会接着检查。");
  assert.equal(why("not_updated_here"), "还没有可靠版：这份数据不是 WeQuant 自己更新出来的，不会自动选。你可以自己标。");
  assert.equal(why("ruled_out"), "还没有可靠版，也没有在观察的：下一次更新以后会重新开始观察。");
  assert.equal(why("something newer" as never), "");
});

test("the errors that are the reason lead to the page's list of them; only where that is the version in use's", () => {
  assert.equal(forErrors(list([now], { no_candidate: "first_build_errors" })), true);
  assert.equal(forErrors(list([before, now], { no_candidate: "new_errors" })), true);
  assert.equal(forErrors(list([now], { no_candidate: "check_failed" })), false);
  assert.equal(forErrors(list([good, now], { no_candidate: "new_errors" })), false);
  assert.equal(forErrors(list([watched, now], { no_candidate: "new_errors" })), false);
  const found = version(4, ["previous"], { ruled_out: "error_issue" });
  assert.equal(errorsSeen(found, list([found, now])), true);
  assert.equal(errorsSeen(before, list([before, now])), false);
  assert.equal(errorsSeen({ ...found, readable: false }, list([found, now])), false);
  assert.equal(errorsSeen(found, list([found, now], { rolled_back_from: 5 })), false);
});

test("going back says what changes, what goes, how long it can be undone and where the update goes on", () => {
  assert.deepEqual(question("use", before, four, would({ removed_by_next_version: [now], next_update_from: "2026-12-25" })), {
    title: "退回到 20261224.1？",
    lines: [
      "选股、个股和今日页马上改用它。",
      "数据到哪天：2026-12-25 → 2026-12-24",
      "现在不会删掉任何版本。",
      `想反悔，随时可以回到 20261225.1。${NEXT}，它会删掉，就回不去了。`,
      "下次更新从 2026-12-25 接着补，这几天重新下载。",
    ],
    go: "退回到 20261224.1",
    stay: "取消",
  });
  // To the small first build: fewer years and stocks, and the versions between go.
  const wide = { first_date: "2006-01-04", scope_label: "沪深300 + 中证500", stock_count: 2412 };
  const grown = list([good, version(3, ["candidate"], wide), version(4, ["previous"], wide), version(5, ["current", "reliable"], { ...wide, reliable_by: "user" })]);
  assert.deepEqual(question("use", good, grown, would({ removed: [before, watched], next_update_from: null })).lines, [
    "选股、个股和今日页马上改用它。",
    "数据到哪天：2026-12-25 → 2026-12-21",
    "数据从哪天：2006-01-04 → 2023-01-03",
    "股票：沪深300 + 中证500，2,412 只 → 沪深300，1,358 只",
    "会马上删掉 20261224.1 和 20261223.1，不能恢复。",
    "想反悔，随时可以回到 20261225.1。",
    "下次更新从那以后接着补，这几天重新下载。",
  ]);
  // To before a piece of history: the same last day, so no day is downloaded again.
  const piece = version(4, ["previous"], { last_trade_date: "2026-12-25", first_date: "2024-01-02" });
  assert.deepEqual(question("use", piece, list([piece, now]), would({ removed_by_next_version: [now] })).lines, [
    "选股、个股和今日页马上改用它。",
    "数据从哪天：2023-01-03 → 2024-01-02",
    "现在不会删掉任何版本。",
    `想反悔，随时可以回到 20261225.1。${NEXT}，它会删掉，就回不去了。`,
  ]);
  // One that does not read: what it holds is compared where its record says it.
  const used = version(5, ["current"], UNKNOWN);
  assert.deepEqual(question("use", before, list([before, used]), would({ removed_by_next_version: [used] })).lines, [
    "选股、个股和今日页马上改用它，数据到 2026-12-24。",
    "现在不会删掉任何版本。",
    `版本 5 读不出来，退回以后回不去。${NEXT}，它会删掉。`,
    "下次更新从 2026-12-28 接着补，这几天重新下载。",
  ]);
  const damaged = version(5, ["current"], { readable: false, stock_count: 1400 });
  assert.deepEqual(question("use", before, list([before, damaged]), would({ removed_by_next_version: [damaged] })).lines, [
    "选股、个股和今日页马上改用它。",
    "数据到哪天：2026-12-25 → 2026-12-24",
    "股票：沪深300，1,400 只 → 沪深300，1,358 只",
    "现在不会删掉任何版本。",
    `20261225.1 读不出来，退回以后回不去。${NEXT}，它会删掉。`,
    "下次更新从 2026-12-28 接着补，这几天重新下载。",
  ]);
});

test("marking one reliable says that it stays, and always what becomes of the one that was", () => {
  const FOREVER = "它会一直留着，直到你取消。以后不再自动换可靠版。";
  const mark = (v: KeptVersion, all: KeptVersions, w = would()) => question("mark_reliable", v, all, w);
  assert.deepEqual(mark(now, four, would({ removed: [good] })), {
    title: "把 20261225.1 标为可靠？", lines: [FOREVER, "现在的可靠版 20261221.1 会马上删掉，不能恢复。"], go: "标为可靠", stay: "取消",
  });
  const both = version(4, ["previous", "reliable"]);
  assert.deepEqual(mark(now, list([both, now])).lines, [FOREVER, "20261224.1 不再是可靠版。它还是上一版，先留着。"]);
  assert.deepEqual(mark(before, list([before, version(5, ["current", "reliable"])])).lines, [FOREVER, "20261225.1 不再是可靠版。它正在使用，先留着。"]);
  assert.deepEqual(mark(now, list([before, now])).lines, [FOREVER, "不会删掉任何版本。"]);
  assert.deepEqual(mark(version(4, ["previous"], { ruled_out: "marked_bad" }), list([before, now])).lines.at(-1), "你标的「有问题」会一起去掉。");
  assert.deepEqual(mark(good, four), {
    title: "一直留着 20261221.1？", lines: ["它还是可靠版，以后不再自动换成更新的一版，直到你取消。", "不会删掉任何版本。"], go: "一直留着", stay: "取消",
  });
});

test("clearing the mark says what is reliable then, and its two buttons are not both 取消", () => {
  const mine = version(1, ["reliable"], { reliable_by: "user" });
  const all = list([mine, watched, before, now]);
  const clear = (w: VersionChanged, v = mine, l = all) => question("clear_reliable", v, l, w);
  assert.deepEqual(clear(would({ removed: [mine], reliable_after: watched })), {
    title: "取消 20261221.1 的可靠标记？", lines: ["恢复自动。20261223.1 已经观察满 7 天，马上成为可靠版。", "20261221.1 会马上删掉，不能恢复。"], go: "取消标记", stay: "不改了",
  });
  assert.equal(clear(would({ removed: [mine], candidate_after: { id: watched.id, name: watched.name!, full_at: watched.full_at! } })).lines[0], "恢复自动。暂时没有可靠版：20261223.1 到 2026-12-30 才满 7 天。");
  const used = version(5, ["current", "reliable"], { reliable_by: "user" });
  assert.deepEqual(clear(would(), used, list([before, used])).lines, ["恢复自动。暂时没有可靠版，要等以后的一版观察满 7 天。", "它正在使用，先留着。"]);
  const left = version(5, ["previous", "reliable"], { reliable_by: "user" });
  assert.equal(clear(would(), left, list([version(3, ["current"]), left], { rolled_back_from: 5 })).lines[1], "它是退回前的那一版，先留着。");
});

test("marking one bad says whether it goes, what is reliable then, and that the later ones may have the same in them", () => {
  const bad = (v: KeptVersion, l: KeptVersions, w: VersionChanged) => question("mark_bad", v, l, w);
  assert.deepEqual(bad(watched, four, would({ removed: [watched], built_on_it: [before, now] })), {
    title: "把 20261223.1 标为有问题？",
    lines: ["它不再观察，会马上删掉，不能恢复。", "后来的 20261224.1 和 20261225.1 是接在它后面更新的，同样的问题可能也在里面。要避开，请退回到更早的一版。"],
    go: "标为有问题", stay: "取消",
  });
  const all = [watched, before, now];
  assert.deepEqual(bad(good, four, would({ removed: [good], built_on_it: all, candidate_after: { id: watched.id, name: watched.name!, full_at: watched.full_at! } })).lines, [
    "它不再是可靠版，会马上删掉，不能恢复。",
    "暂时没有可靠版：20261223.1 到 2026-12-30 才满 7 天。",
    "后来的 20261223.1、20261224.1 和 20261225.1 是接在它后面更新的，同样的问题可能也在里面。",
  ]);
  const mine = version(1, ["reliable"], { reliable_by: "user" });
  assert.equal(bad(mine, list([mine, ...all]), would({ removed: [mine], reliable_after: watched })).lines[1], "你的标记一起取消，恢复自动。20261223.1 已经观察满 7 天，马上成为可靠版。");
  assert.deepEqual(bad(before, list([before, now]), would({ removed_by_next_version: [before], built_on_it: [now] })).lines, [
    `它以后不会自动当可靠版。现在不删，${NEXT}会删掉。`,
    "后来的 20261225.1 是接在它后面更新的，同样的问题可能也在里面。",
  ]);
  const both = version(4, ["previous", "candidate"]);
  assert.equal(bad(both, list([both, now]), would({ removed_by_next_version: [both] })).lines[0], `它不再观察。现在不删，${NEXT}会删掉。`);
});

test("once it is done", () => {
  assert.equal(doneText("use", before, four, would()), "已退回到 20261224.1，所有页面已经换成它的数据。");
  assert.equal(doneText("use", version(5, ["previous"]), list([version(3, ["current"])]), would()), "已回到 20261225.1，所有页面已经换成它的数据。");
  assert.equal(doneText("mark_reliable", now, four, would()), "已把 20261225.1 标为可靠，会一直留着。");
  assert.equal(doneText("mark_reliable", good, four, would()), "会一直留着 20261221.1。");
  assert.equal(doneText("clear_reliable", good, four, would({ reliable_after: watched })), "已取消标记，20261223.1 现在是可靠版。");
  assert.equal(doneText("clear_reliable", good, four, would()), "已取消标记，暂时没有可靠版。");
  assert.equal(doneText("mark_bad", watched, four, would()), "已把 20261223.1 标为有问题。");
});

test("above every page while a file of the version in use is damaged: which, and that there is no way back where no other reads", () => {
  const broken = { ...now, readable: false, hint: "这一版的数据文件 a.bin 不见了，要用到它的地方会出错。" };
  assert.deepEqual(damagedText(broken, list([before, broken])), { title: "正在使用的 20261225.1 有问题", text: broken.hint });
  assert.equal(damagedText(broken, list([{ ...before, readable: false }, broken])).text, `${broken.hint}没有别的版本可以退回：有备份的话，请从备份恢复。`);
});

test("under the versions, where none can be gone back to: the next update leaves one, but not from one that does not read", () => {
  const broken = { ...now, readable: false };
  assert.equal(aloneText(list([now])), "还没有别的版本可以退回。下次更新以后，会留下现在这一版。");
  assert.equal(aloneText(list([broken])), "没有别的版本可以退回：有备份的话，请从备份恢复。");
  assert.equal(aloneText(list([{ ...before, readable: false }, broken])), "没有别的版本可以退回：有备份的话，请从备份恢复。");
  // Its row says that the other one does not read.
  assert.equal(aloneText(list([{ ...before, readable: false }, now])), "");
  for (const v of [now, broken]) assert.equal(aloneText(list([before, v])), "");
});

test("above every page after going back", () => {
  const status = { data_version_name: "20261218.1", last_trade_date: "2026-12-18", next_trading_day: "2026-12-21" } as DataStatus;
  const from: RolledBackFrom = { id: 5, name: "20261223.1", readable: true, kept: false, state: "s" };
  const said = (f: Partial<RolledBackFrom>, s: Partial<DataStatus> = {}) => backText({ ...status, ...s }, { ...from, ...f });
  assert.deepEqual(said({}), {
    title: "正在使用退回后的数据 20261218.1，到 2026-12-18",
    text: "选股、个股和今日页都按它计算。下次更新从 2026-12-21 接着补。更新、补历史或扩大范围以后，就回不到 20261223.1 了。",
  });
  assert.equal(said({ kept: true }, { next_trading_day: null }).text, "选股、个股和今日页都按它计算。");
  assert.equal(said({ readable: false }).text, "选股、个股和今日页都按它计算。下次更新从 2026-12-21 接着补。原来的 20261223.1 读不出来，回不去。");
});
