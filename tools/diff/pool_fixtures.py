"""The stock pools' part of the library fixture (tools.diff.library_fixtures): the lists pasted text is read as, the
requests that read pools, those of the damaged home, and the sequences that write pools.

- pastes.json: texts with Python's reading of each against STOCKS, synthetic: hand-made ones for every rule, and random
  ones, seeded, of the pieces the rules are about.
- listing.json: BaoStock's list of stocks, and texts with Python's answers to them without data and on csi300's.
- indexed: a data root whose CSI 300 members end before its last day, with two stocks of one name and one without.
"""

from __future__ import annotations

import json
import random
import shutil
from pathlib import Path

import polars as pl

from tools.app_export.fixture import STAMP
from tools.diff.library_writes import Files, Sequence, Step, _json, _refused
from wequant.canonical import document
from wequant.data.raw import BaoStockRaw
from wequant.data.store import Store
from wequant.pools import parse
from wequant.pools.book import PoolBook
from wequant.service.base import Context, not_found
from wequant.service.pools import ParseRequest, pools_parse

SAME, CHANGED, REORDERED = "p-0000aaaa", "p-0000bbbb", "p-0000cccc"
REPEATED, GONE, MOVED = "p-0000dddd", "p-0000eeee", "p-0000ffff"
NO_NAME, NOT_JSON, CODES_TEXT = "p-00000001", "p-00000002", "p-00000003"
NEWER, NO_FORMAT, NOT_UTF8, FOLDER = "p-00000004", "p-00000005", "p-00000006", "p-00000007"
COPY, SHORT_ID = "p-0000aaaa - 副本.json", "p-1.json"  # names WeQuant gives no pool
IDS = ["p-1", "P-0000AAAA", "p-0000AAAA", "p-0000aaaa.json", "../pools/p-0000aaaa", "p-0000aaaa ", "0000aaaa", "p-"]

STOCKS = {  # code -> name, as a version of the data lists them
    "600519.SH": "贵州茅台",
    "000001.SZ": "平安银行",
    "600000.SH": "浦发银行",
    "601111.SH": "同名",
    "000111.SZ": "同名",
    "300750.SZ": "宁德时代",
    "688001.SH": "华兴源创",
    "000002.SZ": "万  科Ａ",  # a name with spaces is never one item
    "600004.SH": "600519",  # a name that is written as a code
    "600006.SH": "Name",  # and as a header
    "600007.SH": None,
    "600008.SH": "",
    "600009.SH": "ST*(1)",
    "600010.SH": "600519.SHX",  # nearly a code
    "123456.SH": "两市同号",  # one number at both exchanges
    "123456.SZ": "两市同号二",
    "920001.BJ": "北交所一",
}
HAND_MADE = [
    "",
    " \t\r\n",
    "600519",
    "600519.SH sh600519 SH.600519 Sh.600519.sH 600519.sh",
    "ſh600519 ſH.600519 600519.ſh ſz000001 000001.ſZ",  # Python's re takes ſ for s, and upper() makes it S
    "000001",
    "sz000001.SZ sh000001 sh000300 000300 000300.SH 399300 399001.SZ 510300 159915 sz.159915 161725 588000",
    "sh600519.SZ sz600519 bj600519 600519.BJ sh430047.BJ",  # exchanges that do not fit
    "123456 123456.SH sz123456",
    "430047 830001 920001 bj920001 920001.BJ 92 899050 899050.BJ 400001 800001 900901 200011",
    "６００５１９ ６00519 60051９ 60051 6005190 600519. .600519 sh..600519 600519.S 600519.SHH 600519SH 600519.SH.",
    "贵州茅台，平安银行;浦发银行；宁德时代、华兴源创|同名",
    "万  科Ａ 万 科Ａ",
    "代码,名称\n600519,贵州茅台\n000001,平安银行\n",
    "股票代码\t股票名称\n证券代码\t证券简称\t证券名称\t简称\nCode,NAME,Symbol\nſymbol cODE",
    "\ufeff代码,名称\n\ufeff600519,\ufeff贵州\ufeff茅台",
    "600519\x1c000001\x1d600000\x1e300750\x1f688001\x85601111.SH\xa0000111.SZ\u2028600009\u3000600007\u200b600008",
    "ST*(1) st*(1) \x00 600519\x00 \"600519\" '600519' 600519/000001 600519:000001 600519。000001",
    "600004 Name name 600006 600519.SHX 600519.SH",
    "600519 600519 贵州茅台 sh600519",
    ",,;;||、、",
    "找不到 找不到",
]
PIECES = [
    *("600519", "000001", "600000", "601111", "123456", "000300", "399300", "510300", "430047", "920001", "999999"),
    *("SH", "sh", "Sz", "BJ", "ſh", "sZ", ".", ".", "s", "K", "\u212a", "0", "5", "６", "٣"),
    *("贵州茅台", "同名", "平安银行", "代码", "name", "CODE", "名称", "ST", "*"),
    *(
        " ",
        ",",
        "，",
        ";",
        "；",
        "、",
        "|",
        "\n",
        "\r\n",
        "\t",
        "\u3000",
        "\xa0",
        "\x1f",
        "\ufeff",
        "\u200b",
        "。",
        "/",
    ),
]


def pastes() -> dict:
    """The stocks, and each text with what Python reads in it."""
    rng = random.Random(20261222)
    drawn = ["".join(rng.choices(PIECES, k=rng.randint(1, 24))) for _ in range(1500)]
    rows = []
    for text in [*HAND_MADE, *drawn]:
        found = parse(text, STOCKS)
        if any(u.reason == "ambiguous" and _names_two_exchanges(u.item) for u in found.unparsed):
            continue  # Python lists those candidates in the order of a set of strings, another in each process
        rows.append({"text": text, "codes": found.codes, "duplicates": found.duplicates})
        rows[-1]["unparsed"] = [[u.item, u.reason, list(u.candidates)] for u in found.unparsed]
    return {"stocks": STOCKS, "rows": rows}


def _names_two_exchanges(item: str) -> bool:
    return item[:1].isalpha() and item[-1:].isalpha() and any(c.isdigit() for c in item)


def pool(home: Path, id: str, name: str, codes: list[str], stamp: str = STAMP) -> None:
    book = PoolBook(home, lambda: stamp)
    book._new_id = lambda: id  # a fixed id, so that the strategies can name it
    book.save(name, codes)


def indexed(csi300: Path, into: Path) -> Path:
    """csi300's data with a version 3 whose CSI 300 members end three days before its last day, and other names; no raw
    layer, whose securities list Python reads beside the version's and the App has not."""
    shutil.copytree(csi300, into, ignore=shutil.ignore_patterns("strategies", "pools", "cache", "raw"))
    store = Store(into, clock=lambda: STAMP)
    days = store.read_table("calendar", columns=["date"])["date"].sort()
    stocks = store.read_table("securities")
    codes, last = stocks["code"].sort(), len(days) - 1
    spans = [(0, 0, last - 3), (1, 0, last - 4), (2, last - 3, last - 3), (3, last - 9, last - 5), (4, 5, last - 3)]
    rows = {
        "index_code": ["399300.SZ"] * len(spans),
        "code": [codes[k] for k, _, _ in spans],
        "start_date": [days[a] for _, a, _ in spans],
        "end_date": [days[b] for _, _, b in spans],
    }
    members = store.read_table("index_members")
    names = {codes[0]: "同名", codes[1]: "同名", codes[2]: None}
    renamed = pl.col("code").replace_strict(names, default=pl.col("name"), return_dtype=pl.String).alias("name")
    changed = {"index_members": pl.DataFrame(rows, schema=members.schema), "securities": stocks.with_columns(renamed)}
    store.commit({}, replace=changed)
    pool(into, SAME, "有名字的", [codes[2], codes[0], codes[5], "600999.SH"], "2026-01-02T00:00:00+00:00")
    pool(into, CHANGED, "早一天的", [codes[1]], "2026-01-01T00:00:00+00:00")
    pool(into, REORDERED, 'a,"b"\n空', [])
    return into


def reads(codes: list[str], ids: list[str]) -> list[tuple[str, dict]]:
    """The requests that read pools: the list, each of ids, a paste of codes, and the indexes' members."""
    found = [("pools_list", {})]
    found += [(operation, {"id": id}) for id in [*ids, GONE] for operation in ("pools_show", "pools_export")]
    texts = [",".join(codes), "同名 " + codes[0][:6] + "\n999999", "", "演示23;演示99"]
    found += [("pools_parse", {"text": text}) for text in texts]
    versions = ({}, {"data_version": 2})  # the App keeps no version 1 here
    found += [("pools_from_index", {"index": index} | v) for index in ("000300.SH", "000905.SH") for v in versions]
    refused = [("pools_from_index", {"index": "000906.SH"}), ("pools_show", {"id": ""}), ("pools_export", {})]
    return found + refused


def damage(pools: Path, codes: list[str]) -> None:
    """The damaged home's pool files: none as WeQuant writes it."""
    good = {"format": 1, "id": "", "name": "名单", "codes": codes, "created_at": STAMP, "modified_at": STAMP}
    without = lambda key: {k: v for k, v in good.items() if k != key}  # noqa: E731
    files = {
        NO_NAME: document(without("name") | {"id": NO_NAME}),
        NOT_JSON: b"\x00\x01",
        CODES_TEXT: document(good | {"id": CODES_TEXT, "codes": "600010.SH"}),
        NEWER: document(good | {"id": NEWER, "format": 2}),
        NO_FORMAT: document(without("format") | {"id": NO_FORMAT}),
        NOT_UTF8: document(good | {"id": NOT_UTF8, "name": "X"}).replace(b"X", b"\xff"),
    }
    for id, data in files.items():
        (pools / f"{id}.json").write_bytes(data)
    (pools / f"{FOLDER}.json").mkdir()
    (pools / f"{FOLDER}.json" / "kept").write_bytes(b"x")  # so that a copy of the home keeps the folder
    for name in (COPY, SHORT_ID, "P-0000AAAA.json", "notes.json"):
        (pools / name).write_bytes((pools / f"{SAME}.json").read_bytes())
    moved = pools / f"{MOVED}.json"
    moved.write_bytes(moved.read_bytes().replace(MOVED.encode(), GONE.encode()))


def listing(csi300: Path, scratch: Path) -> dict:
    """BaoStock's list, of stocks of csi300's version and others, with Python's answers where the raw layer has it."""
    held = Store(csi300).read_table("securities", columns=["code", "name"]).sort("code").rows()
    (renamed, old_name), (unnamed, kept_name), (unlisted, its_name) = held[:3]
    others = {
        "sh.605555": "新上市",
        "sz.000998": "第二次没有名字",
        "sz.000999": "",
        "sz.301999": its_name,
        "bj.430047": "北交所一",
    }
    as_sent = lambda code: f"{code[7:].lower()}.{code[:6]}"  # noqa: E731
    listed = {as_sent(renamed): "改了名", as_sent(unnamed): ""} | others
    fields = ["code", "code_name", "ipoDate", "outDate", "type", "status"]
    rows = [[code, name, "2001-01-01", "", "1", "1"] for code, name in listed.items()]
    rows += [
        ["sh.605556", "一只基金", "2001-01-01", "", "5", "1"],
        ["sh.605555", "又改了名", "2001-01-01", "", "1", "1"],
        ["sz.000998", "", "2001-01-01", "", "1", "1"],
    ]
    names = ["改了名", old_name, kept_name, its_name, "新上市", "又改了名", "北交所一", "一只基金"]
    codes = ["605555", "000998", "sz000999", "301999.SZ", "605556", "430047", renamed, unnamed, unlisted, "605557"]
    texts = [" ".join(codes), "\n".join(names), "605555,又改了名", "没有这只"]
    bare = scratch / "listing"
    of_data = shutil.copytree(csi300, scratch / "listing-csi300", ignore=shutil.ignore_patterns("raw"))
    answers = []
    for name, home in (("", bare), ("csi300", of_data)):
        path = BaoStockRaw.at(home).stock_basic
        path.parent.mkdir(parents=True)
        pl.DataFrame(rows, schema=dict.fromkeys(fields, pl.String), orient="row").write_parquet(path)
        parsed = [pools_parse(ParseRequest(text=text), Context(home=home)).model_dump(mode="json") for text in texts]
        answers += [{"home": name, "text": text, "answer": answer} for text, answer in zip(texts, parsed)]
    return {"fields": fields, "rows": rows, "answers": answers}


BROKEN = {
    id: (
        "bad_file",
        "not a stock pool as WeQuant writes it",
        "股票池文件 {path} 坏了，读不出来，没有改动它：可以用备份替换它，不要了就把它删掉",
    )
    for id in (NO_NAME, NOT_JSON, CODES_TEXT, NO_FORMAT, NOT_UTF8)
} | {
    NEWER: (
        "saved_by_newer",
        "saved by a newer WeQuant: a stock pool of format 2",
        "这个股票池是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看",
    )
}
MISNAMED = "文件名 “{name}” 不是 WeQuant 的写法，没有当作股票池：不要了就把它删掉"


def refusal(id: str) -> str:
    """The App's refusal of a pool of the damaged home."""
    code, why, hint = BROKEN[id]
    path = f"{{home}}/pools/{id}.json"
    return _refused(code, f"{path}: {why}", ["id"], hint.format(path=path))


def unknown(id: str) -> str:
    """The App's refusal of an id that is none; nothing is looked for."""
    return _refused("unknown_pool", f"no stock pool {id!r}", ["id"], None, not_found)


def unreadable() -> list[dict]:
    """pools_list's unreadable in the damaged home, by file name."""
    found = {f"{id}.json": (BROKEN[id][0], BROKEN[id][2]) for id in BROKEN}
    found |= {name: ("bad_name", MISNAMED.format(name=name)) for name in (COPY, SHORT_ID)}
    rows = [{"file": name, "code": code, "hint": hint} for name, (code, hint) in sorted(found.items())]
    return [row | {"hint": row["hint"].replace("{path}", "{home}/pools/" + row["file"])} for row in rows]


def drift_unknown(answer: dict, id: str) -> None:
    """strategy_validate's answer where the strategy's pool does not read: no drift, and why."""
    reason = "它是用更新版本的 WeQuant 保存的" if id == NEWER else "它的文件坏了"
    text = f"the strategy's stock pool 「旧名」 cannot be read now ({reason}); its own copy of the list is used"
    warning = {"code": "pool_unreadable", "text": text, "params": {"pool": "「旧名」", "reason": reason}}
    answer.update(pool_drift=None, warnings=[*answer["warnings"], warning])


def _files(*pools: dict) -> Files:
    whole = {"format": 1, "created_at": "2025-12-01T01:02:03+00:00", "modified_at": "2025-12-02T01:02:03+00:00"}
    return {f"pools/{p['id']}.json": document(whole | p) for p in pools}


def sequences() -> list[Sequence]:
    """The pools written in a data root without data."""
    codes = ["600519.SH", "000001.SZ", "830001.BJ"]
    save = lambda **body: Step("pools_save", body)  # noqa: E731
    by_id = lambda operation, id: Step(f"pools_{operation}", {"id": id})  # noqa: E731
    old = _files(
        {"id": SAME, "name": "旧的", "codes": codes[:1]}, {"id": "p-00000002", "name": "占着编号", "codes": []}
    )
    written = [save(name="自选", codes=codes), by_id("show", "p-00000001"), Step("pools_list", {})]
    refused = [{"name": " \u3000\x1f"}, {"name": ""}, {"name": "a", "codes": ["600519"]}, {"codes": []}]
    refused += [{"name": "a", "codes": codes[:1] * 2}, {"name": "a", "id": GONE}, {"name": " ", "id": GONE}, {}]
    damaged = {f"pools/{SAME}.json": b'{"format": 1', "pools/other.txt": b"x"}
    newer = _files({"id": SAME, "name": "新版的", "codes": codes, "format": 2})
    ids = [Step(f"pools_{op}", {"id": id}, "unknown_pool", unknown(id)) for id in IDS for op in ("show", "delete")]
    return [
        Sequence("a new pool, shown and listed", written),
        Sequence(
            "renamed and refilled: its id and its creation stay",
            [save(id=SAME, name=" 新 名 ", codes=codes[::-1]), save(id=SAME, name='引号"和\\', codes=[])],
            old,
        ),
        Sequence("a new id skips those that exist", [save(name="一"), save(name="二")], old),
        Sequence("deleted, and then not there", [by_id("delete", SAME), by_id("delete", SAME)], old),
        Sequence("exported without names", [by_id("export", SAME)], old),
        Sequence("what no pool is saved with", [save(**body) for body in refused], old),
        Sequence("no index's members without data", [Step("pools_from_index", {"index": "000300.SH"})]),
        Sequence("no pool", [by_id(op, GONE) for op in ("show", "delete", "export")]),
        Sequence("ids WeQuant gives no pool are looked for nowhere", ids, old),
        Sequence("a damaged pool is neither written over nor deleted", _refused_as(NOT_JSON), damaged, after=damaged),
        Sequence("nor is one a newer WeQuant saved", _refused_as(NEWER), newer, after=newer),
    ]


def _refused_as(id: str) -> list[Step]:
    """All that opens, changes or exports the pool SAME, whose file is as the damaged home's id."""
    answer = refusal(id).replace(id, SAME)
    asked = (("show", {}), ("delete", {}), ("export", {}), ("save", {"name": "a"}))
    return [Step(f"pools_{op}", {"id": SAME} | body, BROKEN[id][0], answer) for op, body in asked]


def written() -> str:
    return _json(pastes())


def body(request: dict) -> bytes:
    return json.dumps(request, ensure_ascii=False).encode()
