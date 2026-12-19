/** Class names shared by the Services, Logs and Security pages. */

export const CARD = "rounded-xl bg-slate-900 border border-slate-800";

export const BUTTON =
  "inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold border transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed";
export const BUTTON_NEUTRAL = `${BUTTON} bg-slate-900 hover:bg-slate-800 text-slate-200 border-slate-800`;
export const BUTTON_PRIMARY = `${BUTTON} bg-blue-600 hover:bg-blue-500 text-white border-blue-500`;
export const BUTTON_DANGER = `${BUTTON} bg-rose-500/10 hover:bg-rose-500/20 text-rose-300 border-rose-500/30`;

export const ROW_BUTTON =
  "inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold border cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed";
export const ROW_BUTTON_NEUTRAL = `${ROW_BUTTON} bg-slate-950 hover:bg-slate-800 text-slate-300 border-slate-800`;
export const ROW_BUTTON_BLUE = `${ROW_BUTTON} bg-blue-500/10 hover:bg-blue-500/20 text-blue-300 border-blue-500/30`;
export const ROW_BUTTON_DANGER = `${ROW_BUTTON} bg-rose-500/10 hover:bg-rose-500/20 text-rose-300 border-rose-500/30`;

export const TABLE = "w-full text-left border-collapse text-xs";
export const THEAD =
  "bg-slate-950/95 border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]";
export const TH = "py-2.5 px-3 font-semibold";
export const TD = "py-2 px-3";

export const TAB_BAR = "inline-flex rounded-xl bg-slate-900 border border-slate-800 p-0.5";
export const TAB_BUTTON =
  "flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer";
export const TAB_ACTIVE = "bg-cyan-500/20 text-cyan-300";
export const TAB_IDLE = "text-slate-400 hover:text-slate-200";

export const INPUT =
  "bg-slate-900 border border-slate-800 focus:border-blue-500 rounded-xl px-3 py-1.5 text-xs text-slate-100 placeholder-slate-600 outline-none";
export const SELECT =
  "bg-slate-900 border border-slate-800 rounded-xl px-2.5 py-1.5 text-xs text-slate-200 outline-none cursor-pointer";

export const BANNER_WARN =
  "flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200";
export const BANNER_ERROR =
  "flex items-start gap-2 rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-200";
export const BANNER_INFO =
  "flex items-start gap-2 rounded-xl bg-slate-900 border border-slate-800 px-3.5 py-2.5 text-xs text-slate-400";
