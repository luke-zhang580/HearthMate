/**
 * 作用域槽位：进入时写值、出口 try/finally 恢复上一层（R-08 / O-11）。
 *
 * 取代「模块级变量 + 各调用方在每个出口手工置 null」的纪律式写法：
 * 那种写法只要中途抛异常或多一个 return 分支就会把值泄漏给下一次构建（懒加载器串台）。
 * 槽位支持嵌套：内层传 null 可在懒加载列表里插入同步写背景的小列表，出口自动还原外层值。
 */

export interface ScopedSlot<T> {
  /** 当前作用域内的值；不在任何 withValue 内为 null */
  get(): T | null;
  /** 在 value 作用域内运行 body；无论正常返回还是抛出，出口恢复上一层的值 */
  withValue<R>(value: T | null, body: () => R): R;
}

export function makeScopedSlot<T>(): ScopedSlot<T> {
  let current: T | null = null;
  return {
    get(): T | null {
      return current;
    },
    withValue<R>(value: T | null, body: () => R): R {
      const prev = current;
      current = value;
      try {
        return body();
      } finally {
        current = prev;
      }
    },
  };
}
