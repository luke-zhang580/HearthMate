/** LoadingScreen.log 解析：追踪当前游戏场景（主界面/构筑/竞技场/对局中…） */

const RE_SCENE = /LoadingScreen\.OnSceneLoaded\(\) - prevMode=(\w+) currMode=(\w+)/;

export class LoadingScreenParser {
  scene?: string;
  onChange?: (scene: string) => void;

  handleLine(raw: string): void {
    const m = RE_SCENE.exec(raw);
    if (m) {
      const next = m[2];
      if (next !== this.scene) {
        this.scene = next;
        this.onChange?.(next);
      }
    }
  }

  reset(): void {
    this.scene = undefined;
  }
}
