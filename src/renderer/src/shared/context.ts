/**
 * 渲染层共享模块的 state 访问点。
 *
 * app.ts / overlay.ts 各自持有模块级 `state`（并会整体重赋值，如主播模式乐观脱敏），
 * 共享模块不能直接引用它们；入口在模块初始化时注入一个「读最新 state」的闭包，
 * 共享函数一律经 currentState() 取值，保证与入口自身读到的是同一份引用。
 */

export type SharedStateGetter = () => AppState | null;

let getState: SharedStateGetter = () => null;

/** 入口（app.ts / overlay.ts）在模块顶层调用一次，注入自己的 state 读取闭包 */
export function initSharedState(getter: SharedStateGetter): void {
  getState = getter;
}

/** 共享模块读取当前入口的最新 state；入口尚未初始化时为 null */
export function currentState(): AppState | null {
  return getState();
}
