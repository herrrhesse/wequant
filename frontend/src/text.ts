// Interface wording (Chinese only). Backend codes are never translated here: their labels come from `labels`.
import { IPC } from "./api/transport.ts";

export const tx = {
  app: { brand: "WeQuant", loading: "正在读取…" },
  nav: { label: "主导航", today: "今日", strategy: "策略", picks: "选股", backtest: "回测", data: "数据", locked: "先把数据准备好" },
  about: {
    title: "关于 WeQuant 微框",
    footer: (version: string) => `关于 WeQuant · 版本 ${version}`,
    version: "版本",
    license: "许可证",
    mit: "MIT 许可证",
    intro: "WeQuant 是在你自己电脑上运行的 A 股量化研究工具：数据、策略和回测记录都只存在本机。",
    thirdParty: "第三方组件的许可证",
    thirdPartyNote: "WeQuant 用到的开源组件，包括 App 程序里的 Rust 库和页面里的 npm 包，以及它们各自的许可证全文。",
    missing: "没有读到许可证文件。安装目录里有一份：THIRD-PARTY-LICENSES.md。",
  },
  // 关于: where faults are reported and the app's log is (src/components/Report.tsx).
  report: {
    title: "遇到问题",
    issues: "报告问题或者提建议：",
    address: "https://github.com/herrrhesse/wequant/issues",
    openIssues: "打开反馈页",
    copyAddress: "复制地址",
    log: "日志：",
    openLog: "打开文件夹",
    copyPath: "复制路径",
    logNote: "程序崩溃和操作失败的原因记在日志里，不写策略内容。它只存在这台电脑上，不会自动上传。报告问题时附上它，更容易查清原因；发出来之前先看一眼内容，里面可能有文件夹的名字。",
    failed: "没能打开。请复制上面的内容，自己到浏览器或文件管理器里打开。",
  },
  // The desktop app's updates (src/update/): the bar at the foot of the page and 关于's 检查更新.
  update: {
    region: "新版本",
    found: (version: string) => `WeQuant 有新版本：${version}`,
    current: (version: string) => `当前版本 ${version}`,
    notes: "更新说明",
    install: "安装新版本…",
    later: "以后再说",
    jobs: "正在确认有没有后台任务在运行…",
    waiting: (count: number, kinds: string) =>
      `新版本已经下载好。有 ${count} 个后台任务在运行${kinds ? `（${kinds}）` : ""}，等它们结束后再安装，安装前会先问你。`,
    stopWaiting: "不等了",
    asking: "请在弹出的窗口里确认是否安装。",
    downloading: (version: string, pct: number | null, again: boolean) =>
      `${again ? "刚才的下载地址出了问题，正在换一个地址重新下载" : "正在下载"} WeQuant ${version}${pct === null ? "…" : `：${pct}%`}`,
    asksLater: "下载时可以照常使用；下载好后会先问你，再安装。",
    installing: (version: string) => `正在安装 WeQuant ${version}，装好后会自动重新打开。`,
    failed: (why: string) => `没有装上：${why}`,
    retry: "重试",
    check: "检查更新",
    checking: "正在检查更新…",
    latest: (version: string) => `已是最新版本 ${version}`,
    available: (version: string) => `有新版本 ${version}`,
    installVersion: (version: string) => `安装 ${version}…`,
    checkFailed: (why: string) => `检查失败：${why}`,
    detail: (message: string) => `详情：${message}`,
    question: (version: string, os: string, afterJobs: boolean) =>
      `${afterJobs ? "后台任务已经结束。" : `WeQuant ${version} 已经下载好。`}现在安装${afterJobs ? ` WeQuant ${version} ` : ""}吗？\n\n安装时 WeQuant 会关闭，装好后自动重新打开。${os === "linux" ? "系统可能会要求输入你的登录密码。" : ""}`,
    /** Why, by the app's code (src-tauri/src/updates.rs). */
    why: {
      network: "连不上更新服务器，请检查网络后再试。",
      no_release: "更新服务器上没有找到已发布的版本。",
      no_package: "新版本里没有适合这台电脑的安装包。",
      invalid: "更新服务器返回的版本信息看不懂。",
      signature: "安装包的签名不对，为了安全没有安装。",
      install_refused: "系统没有允许安装，可能是取消了输入密码。",
      jobs_unknown: "没能确认有没有后台任务在运行，为了不打断任务没有安装。",
      not_found: "版本信息已经过期，请重新检查更新。",
      unanswered: "App 没有回应。",
    } as Record<string, string>,
    whyOther: "更新出错了。",
  },
  search: { label: "搜索股票", placeholder: "代码或名称，如 600036 或 招商", none: "没有匹配的股票", failed: "搜索失败" },
  prefs: {
    conv: "涨跌颜色",
    cn: "红涨绿跌",
    intl: "绿涨红跌",
    theme: "外观",
    light: "浅色",
    dark: "深色",
    system: "跟随系统",
    dev: "开发者模式",
    devOn: "开发者模式：开",
    devTitle: IPC ? "显示内容哈希、版本号和 JSON 视图" : "显示复制命令、内容哈希、版本号和 JSON 视图",
  },
  status: {
    label: "数据状态",
    labels: "名称和提示的中文说明",
    labelsSo: "页面上有些地方会空着，刷新页面再试。",
    setup: "首次设置的进度",
    setupSo: "已有的数据照常可用。",
    latest: "本地最新交易日",
    version: (name: string) => `版本 ${name}`,
    pending: (n: number) => `待处理的数据问题 ${n} ›`,
  },
  boards: { main: "主板", chinext: "创业板", star: "科创板" } as Record<string, string>,
  weekdays: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"],
  // Saved strategies whose files do not read (strategy/unreadable.ts), where a page would else say there are none.
  archivedOption: (name: string) => `${name}（已归档）`,
  unreadable: {
    // newer: a newer WeQuant saved it, or them, which is no damage.
    option: (name: string, newer: boolean) => `${name}${newer ? "（要更新 WeQuant）" : "（读不出来）"}`,
    all: (newer: number, others: number) =>
      others === 0
        ? "已保存的策略都是更新版本的 WeQuant 保存的，没有坏，更新 WeQuant 以后就能看。"
        : newer === 0
          ? "已保存的策略都读不出来，文件还在，没有被删除。"
          : "已保存的策略都打不开，文件还在，没有被删除。",
    why: "去我的策略看原因",
  },
  common: { copy: "复制", copied: "已复制 ✓", none: "—", retry: "重试", close: "关闭", cancel: "取消", notAdvice: "仅供研究学习，不构成投资建议。" },
};

/** "周三" of an ISO date (display only). */
export function weekday(iso: string): string {
  const d = new Date(`${iso}T00:00:00Z`);
  return Number.isNaN(d.getTime()) ? "" : (tx.weekdays[d.getUTCDay()] ?? "");
}

/** "11月11日" of an ISO date. */
export function cnDate(iso: string): string {
  const [, m, d] = iso.split("-");
  return m && d ? `${Number(m)}月${Number(d)}日` : iso;
}
