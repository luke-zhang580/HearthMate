#!/usr/bin/env bash
# scripts/xtask-parity.sh —— JS 脚本与 `cargo xtask` 逐任务对跑（r13-xtask ④）
#
# 每个用例把同一组参数分别交给 `node scripts/<脚本>.mjs` 与构建好的 xtask 二进制各跑一次（同一 cwd：
# 仓库根），比较退出码、stdout、stderr 是否逐字节相同；声明了产出文件的用例，再逐字节比两侧的产出。
# 结尾打印差异摘要；两侧原始输出、退出码与 diff -u 落在输出目录 <OUT>/<用例 id>/。
#
# 机器负载：**每一步单独经 heavy.sh 排队**——构建 xtask 一次、读 target 目录一次、准备卡牌夹具一次，
# 之后每个用例的 JS 一侧、xtask 一侧各排一次；不整段持锁，别的重型任务可以在两步之间插队。
# node 由 heavy.sh 限堆 4G。
#
# 用法：
#   scripts/xtask-parity.sh                 # 全部用例
#   scripts/xtask-parity.sh golden lint     # 只跑 id 含 golden 或 lint 的用例
#   scripts/xtask-parity.sh --list          # 只列用例，不跑
# 环境变量：
#   HEAVY=<path>           重型任务锁脚本（缺省 /home/ubuntu/work/hm-wt/heavy.sh）
#   XTASK_BIN=<path>       直接用这个 xtask 二进制（跳过构建；须是本检出构建的）
#   HM_PARITY_OUT=<dir>    输出目录（缺省 /data/build/xtask-parity/<时间戳>；/data/build 不可写时放 $TMPDIR）
#   HM_PARITY_CARDS=<file> build-genpool / build-rule-fixture 用的卡牌 JSON 数组（HearthstoneJSON 形状）；
#                          缺省从 data/cards-snapshot-enUS.json.gz 取 .cards（快照不带卡牌文本，genpool 只覆盖到
#                          「全部跳过」的报表路径）
#
# 退出码：0 = 全部「对拍」用例两侧一致；1 = 有差异或某一侧没跑起来；2 = 准备步骤失败。
# 「信息」用例（异常输入：缺参数值、未知参数；r10 验收已列「异常输入差异」）只打印差异，不计入退出码。
#
# 不跑的路径：cross-win / build-sidecar 的正常路径（真编译 Windows 目标）、notices 写盘模式（调 cargo-about
# 改写 THIRD-PARTY-NOTICES.txt）——只对跑它们动手之前就退出的参数校验分支。gen-contract-fixture 会改写
# crates/hm-core/tests/fixtures/appstate.sample.json：每一侧跑完立刻收走产出并还原原文件。
set -uo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
HEAVY=${HEAVY:-/home/ubuntu/work/hm-wt/heavy.sh}
cd "$ROOT" || exit 2

LIST_ONLY=0
FILTERS=()
for a in "$@"; do
  case "$a" in
    --list) LIST_ONLY=1 ;;
    -h | --help)
      sed -n '2,/^set -uo pipefail$/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) FILTERS+=("$a") ;;
  esac
done

if [ -n "${HM_PARITY_OUT:-}" ]; then
  OUT=$HM_PARITY_OUT
elif [ -d /data/build ] && [ -w /data/build ]; then
  OUT=/data/build/xtask-parity/$(date +%Y%m%d-%H%M%S)-$$
else
  OUT=${TMPDIR:-/tmp}/xtask-parity-$(date +%Y%m%d-%H%M%S)-$$
fi
PREP=$OUT/_prep

PASS=()
FAIL=()
INFO_SAME=()
INFO_DIFF=()

log() { printf '%s\n' "$*"; }
die() {
  printf '[xtask-parity] %s\n' "$*" >&2
  exit 2
}

# 用例 id 是否被命令行过滤选中（无过滤 = 全选）。
selected() {
  local id=$1 f
  [ ${#FILTERS[@]} -eq 0 ] && return 0
  for f in "${FILTERS[@]}"; do
    [[ "$id" == *"$f"* ]] && return 0
  done
  return 1
}

# 经 heavy.sh 跑一步（单独排一次锁）：命令自己的 stdout / stderr / 退出码分别落到 <前缀>.stdout / .stderr /
# .code。heavy.sh 自己的「等待锁」提示打在本脚本的 stderr 上，不混进被比对的输出。
heavy_capture() {
  local prefix=$1
  shift
  rm -f "$prefix.code"
  "$HEAVY" bash -c 'p=$1; shift; "$@" >"$p.stdout" 2>"$p.stderr"; echo $? >"$p.code"' _ "$prefix" "$@"
  local rc=$?
  if [ ! -s "$prefix.code" ]; then
    printf '[xtask-parity] heavy.sh 退出 %s，没有拿到命令退出码（被 OOM 杀 / 拿锁失败？）\n' "$rc" >>"$prefix.stderr"
    echo '?' >"$prefix.code"
  fi
}

# diff -u 的改动行数（去掉两行文件头）。
changed_lines() {
  tail -n +3 "$1" | grep -c '^[-+]'
}

# run_case <id> <compare|info> <JS 脚本> <xtask 任务> [--file <产出路径>]… -- [参数…]
#
# --file：该用例会写出的文件（相对仓库根或绝对路径）。跑之前先备份原文件；每一侧跑完立刻把产出收进
# <OUT>/<id>/<js|xt>.files/<序号>，再还原原文件（原来没有就删掉），所以两侧看到的起点相同、仓库不留痕。
run_case() {
  local id=$1 mode=$2 script=$3 task=$4
  shift 4
  local files=()
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    case "$1" in
      --file)
        files+=("$2")
        shift 2
        ;;
      *) die "run_case $id：未知选项 $1" ;;
    esac
  done
  [ "${1:-}" = "--" ] && shift
  local args=("$@")
  selected "$id" || return 0
  if [ "$LIST_ONLY" = 1 ]; then
    printf '  %-26s %-7s node scripts/%s ⇄ xtask %s %s\n' "$id" "$mode" "$script" "$task" "${args[*]}"
    return 0
  fi

  local dir=$OUT/$id i side f
  mkdir -p "$dir/backup" "$dir/js.files" "$dir/xt.files"
  for i in "${!files[@]}"; do
    if [ -e "${files[$i]}" ]; then cp -p "${files[$i]}" "$dir/backup/$i"; fi
  done
  for side in js xt; do
    if [ "$side" = js ]; then
      heavy_capture "$dir/js" node "scripts/$script" "${args[@]}"
    else
      heavy_capture "$dir/xt" "$XTASK" "$task" "${args[@]}"
    fi
    for i in "${!files[@]}"; do
      f=${files[$i]}
      if [ -e "$f" ]; then cp -p "$f" "$dir/$side.files/$i"; fi
      if [ -e "$dir/backup/$i" ]; then cp -p "$dir/backup/$i" "$f"; else rm -f "$f"; fi
    done
  done

  local problems=() cj cx stream a b
  cj=$(cat "$dir/js.code")
  cx=$(cat "$dir/xt.code")
  if [ "$cj" = '?' ] || [ "$cx" = '?' ]; then problems+=("有一侧没跑起来（见 *.stderr）"); fi
  [ "$cj" = "$cx" ] || problems+=("退出码 js=$cj xtask=$cx")
  for stream in stdout stderr; do
    if ! cmp -s "$dir/js.$stream" "$dir/xt.$stream"; then
      diff -u --label "js.$stream" --label "xtask.$stream" "$dir/js.$stream" "$dir/xt.$stream" >"$dir/$stream.diff"
      problems+=("$stream $(changed_lines "$dir/$stream.diff") 行不同")
    fi
  done
  for i in "${!files[@]}"; do
    a=$dir/js.files/$i
    b=$dir/xt.files/$i
    if [ ! -e "$a" ] && [ ! -e "$b" ]; then
      problems+=("两侧都没写出 ${files[$i]}")
    elif ! cmp -s "$a" "$b"; then
      if [ -e "$a" ] && [ -e "$b" ]; then
        diff -u --label "js:${files[$i]}" --label "xtask:${files[$i]}" "$a" "$b" >"$dir/file$i.diff"
        problems+=("产出 ${files[$i]} $(changed_lines "$dir/file$i.diff") 行不同")
      else
        problems+=("产出 ${files[$i]} 只有一侧写出")
      fi
    fi
  done

  local joined='' p
  for p in "${problems[@]}"; do joined+="${joined:+；}$p"; done
  if [ ${#problems[@]} -eq 0 ]; then
    if [ "$mode" = info ]; then INFO_SAME+=("$id"); else PASS+=("$id"); fi
    log "  一致  $id（退出码 $cj）"
  elif [ "$mode" = info ]; then
    INFO_DIFF+=("$id：$joined")
    log "  信息  $id：$joined"
  else
    FAIL+=("$id：$joined")
    log "  差异  $id：$joined"
  fi
}

# ── 用例 ──────────────────────────────────────────────────────────────────────────
# 写成函数：--list 与真跑共用同一张表。夹具路径都在 $PREP 下，由 prepare 准备。
cases() {
  local version
  version=$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' package.json | head -n 1)

  # 门禁类
  run_case lint-attrs compare rust-lint-attrs.mjs lint-attrs --
  run_case dead-pub-fns compare dead-pub-fns.mjs dead-pub-fns --
  run_case i18n-audit compare i18n-audit.mjs i18n-audit --
  run_case i18n-audit-check compare i18n-audit.mjs i18n-audit -- --check
  run_case i18n-audit-json compare i18n-audit.mjs i18n-audit -- --json
  run_case versions compare check-versions.mjs versions --
  run_case versions-tag-ok compare check-versions.mjs versions -- --tag "v$version"
  run_case versions-tag-bad compare check-versions.mjs versions -- --tag v0.0.0-parity
  run_case installer-size-default compare check-installer-size.mjs installer-size --
  run_case installer-size-empty compare check-installer-size.mjs installer-size -- "$PREP/bundle-empty"
  run_case installer-size-sample compare check-installer-size.mjs installer-size -- "$PREP/bundle-sample"
  run_case installer-size-oversize compare check-installer-size.mjs installer-size -- "$PREP/bundle-big"
  # hm-ui 体积门禁（R12-X1）：default 读本检出的 crates/hm-ui/dist（没构建过时两侧同样报「产物目录不存在」）；
  # 其余用 $PREP 下的假产物（体积很小，会提示可下调）；update 在预算文件副本上写回并逐字节比
  run_case ui-size-default compare check-ui-size.mjs ui-size --
  run_case ui-size-sample compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-ok"
  run_case ui-size-two-main compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-two-main"
  run_case ui-size-no-overlay-html compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-no-overlay-html"
  run_case ui-size-leak compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-leak"
  run_case ui-size-base compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-ok" --base HEAD
  run_case ui-size-bad-budget compare check-ui-size.mjs ui-size -- \
    --dist "$PREP/ui-dist-ok" --budget "$PREP/ui-budget-bad.json"
  run_case ui-size-update compare check-ui-size.mjs ui-size --file "$PREP/ui-budget.json" -- \
    --dist "$PREP/ui-dist-ok" --budget "$PREP/ui-budget.json" --update --date 2026-12-31 --commit parity

  # 金标：手工模式（只读）与审计模式（只读）
  run_case golden-manual-default compare golden-diff-check.mjs golden-diff --
  run_case golden-manual-rules compare golden-diff-check.mjs golden-diff -- \
    'reordered:secrets.candidates' 'added:oppPanel' 'changed+removed:opp.hand[*].turnsInHand'
  run_case golden-manual-dir compare golden-diff-check.mjs golden-diff -- \
    --dir fixtures/golden/deckstring 'changed:vectors[*].reencoded'
  run_case golden-manual-base compare golden-diff-check.mjs golden-diff -- --base HEAD~1
  run_case golden-audit compare golden-diff-check.mjs golden-diff -- --audit
  run_case golden-audit-base compare golden-diff-check.mjs golden-diff -- --audit --base HEAD~30
  run_case golden-audit-ci-pr compare golden-diff-check.mjs golden-diff -- \
    --audit --pr-base HEAD~30 --push-before 0000000000000000000000000000000000000000 --branch parity
  run_case golden-audit-ci-push compare golden-diff-check.mjs golden-diff -- \
    --audit --push-before HEAD~1 --branch parity
  run_case golden-audit-full compare golden-diff-check.mjs golden-diff -- --audit --full

  # 生成类（产出写到 $PREP 或写完即还原）
  run_case contract-fixture compare gen-rust-contract-fixture.mjs gen-contract-fixture \
    --file crates/hm-core/tests/fixtures/appstate.sample.json --
  # --dry-run 不写 genPool.json（两侧都不写才是对的），只比报表
  run_case genpool-dry-run compare build-genpool.mjs build-genpool \
    --file "$PREP/genpool-report.json" -- \
    --cards "$PREP/cards.json" --dry-run --out "$PREP/genPool.json" \
    --report "$PREP/genpool-report.json" --date 2026-01-01
  run_case genpool-write compare build-genpool.mjs build-genpool \
    --file "$PREP/genpool-report.json" --file "$PREP/genPool.json" -- \
    --cards "$PREP/cards.json" --out "$PREP/genPool.json" \
    --report "$PREP/genpool-report.json" --date 2026-01-01
  run_case rule-fixture-offline compare build-rule-fixture.mjs build-rule-fixture \
    --file "$PREP/rule-cards.json" -- \
    --cards "$PREP/cards.json" --ids "$PREP/rule-ids.json" --out "$PREP/rule-cards.json" --source parity
  run_case notices-check compare gen-third-party-notices.mjs notices -- --check
  run_case verify-restore-empty compare verify-restore.mjs verify-restore -- "$PREP/restore-empty"
  run_case verify-restore-sample compare verify-restore.mjs verify-restore -- "$PREP/restore-sample"
  run_case verify-restore-missing compare verify-restore.mjs verify-restore -- "$PREP/restore-missing"

  # 构建类：只对跑动手之前就退出的参数校验
  run_case cross-win-target-missing compare cross-build-windows.mjs cross-win -- --target
  run_case sidecar-target-missing compare build-sidecar.mjs build-sidecar -- --target
  run_case sidecar-unknown-arg compare build-sidecar.mjs build-sidecar -- --bogus

  # 信息：异常输入（报错文本两侧可能不同，只看不判）
  run_case golden-base-missing info golden-diff-check.mjs golden-diff -- --base
  run_case golden-dir-missing info golden-diff-check.mjs golden-diff -- --dir
  run_case versions-tag-missing info check-versions.mjs versions -- --tag
  run_case i18n-audit-unknown-arg info i18n-audit.mjs i18n-audit -- --bogus
  run_case ui-size-unknown-arg info check-ui-size.mjs ui-size -- --bogus
}

# ── 准备 ──────────────────────────────────────────────────────────────────────────
prepare_xtask() {
  if [ -n "${XTASK_BIN:-}" ]; then
    XTASK=$XTASK_BIN
  else
    log "[xtask-parity] 构建 xtask（经 heavy.sh）"
    "$HEAVY" cargo build -p xtask || die "cargo build -p xtask 失败"
    heavy_capture "$PREP/metadata" cargo metadata --format-version 1 --no-deps
    local target_dir
    target_dir=$(grep -o '"target_directory":"[^"]*"' "$PREP/metadata.stdout" | head -n 1 | sed 's/^"target_directory":"//; s/"$//')
    [ -n "$target_dir" ] || die "cargo metadata 读不出 target_directory（见 $PREP/metadata.stderr）"
    XTASK=$target_dir/debug/xtask
  fi
  [ -x "$XTASK" ] || die "xtask 二进制不存在或不可执行：$XTASK"
  log "[xtask-parity] xtask = $XTASK"
}

prepare_fixtures() {
  # installer-size：空 bundle、正常大小的两种安装包、超过 40 MiB 总闸的 nsis（稀疏文件，不占盘）
  mkdir -p "$PREP/bundle-empty" "$PREP/bundle-sample/msi" "$PREP/bundle-sample/nsis" "$PREP/bundle-big/nsis"
  truncate -s 9M "$PREP/bundle-sample/msi/HearthMate_0.0.0_x64_en-US.msi"
  truncate -s 11M "$PREP/bundle-sample/nsis/HearthMate_0.0.0_x64-setup.exe"
  truncate -s 50M "$PREP/bundle-big/nsis/HearthMate_0.0.0_x64-setup.exe"
  # verify-restore：空目录、各类文件各一份（JSONL 末尾留半行）、不存在的目录
  mkdir -p "$PREP/restore-empty" "$PREP/restore-sample"
  printf '[{"id":"a"}]\n' >"$PREP/restore-sample/matches.json"
  printf '{"op":"add"}\n' >"$PREP/restore-sample/matches.json.wal"
  printf '{"id":"b"}\n{"id":' >"$PREP/restore-sample/matches.archive.jsonl"
  printf '{}\n' >"$PREP/restore-sample/pending-matches.json"
  printf '{"phase":"done"}\n' >"$PREP/restore-sample/matches.clear-journal.json"
  rm -rf "$PREP/restore-missing"
  # build-rule-fixture：直接给 id 列表（--ids），不走 cargo 导出
  printf '["EX1_287","EX1_289","EX1_294","SCH_706","CORE_CS3_016"]\n' >"$PREP/rule-ids.json"
  # ui-size：两包 + 伴随文件齐全的假产物；主窗 wasm 两个；缺 overlay.html；wasm 里留着本检出的绝对路径（未映射）；
  # 预算文件副本（update 用例写回它）与一份上限对不上 history 的坏预算
  local d
  for d in ui-dist-ok ui-dist-two-main ui-dist-no-overlay-html ui-dist-leak; do
    mkdir -p "$PREP/$d"
    printf '\0asm main' >"$PREP/$d/hm-ui-0123456789abcdef_bg.wasm"
    printf 'export {};\n' >"$PREP/$d/hm-ui-0123456789abcdef.js"
    printf '\0asm overlay' >"$PREP/$d/hm-ui-overlay_bg.wasm"
    printf 'export {};\n' >"$PREP/$d/hm-ui-overlay.js"
    printf '<!doctype html>\n' >"$PREP/$d/overlay.html"
  done
  printf '\0asm main 2' >"$PREP/ui-dist-two-main/hm-ui-fedcba9876543210_bg.wasm"
  rm -f "$PREP/ui-dist-no-overlay-html/overlay.html"
  printf '\0asm %s/crates/hm-contract/src/lib.rs' "$ROOT" >"$PREP/ui-dist-leak/hm-ui-0123456789abcdef_bg.wasm"
  cp crates/hm-ui/size-budget.json "$PREP/ui-budget.json"
  sed '0,/"max": [0-9]*,/s//"max": 1,/' crates/hm-ui/size-budget.json >"$PREP/ui-budget-bad.json"
  # 卡牌夹具：只在选中了用到它的用例时准备
  if selected genpool-dry-run || selected genpool-write || selected rule-fixture-offline; then
    if [ -n "${HM_PARITY_CARDS:-}" ]; then
      cp "$HM_PARITY_CARDS" "$PREP/cards.json" || die "复制 HM_PARITY_CARDS 失败"
    else
      heavy_capture "$PREP/cards-prep" node -e '
        const fs = require("node:fs");
        const zlib = require("node:zlib");
        const snap = JSON.parse(zlib.gunzipSync(fs.readFileSync(process.argv[1])).toString("utf8"));
        fs.writeFileSync(process.argv[2], JSON.stringify(snap.cards));
      ' "$ROOT/data/cards-snapshot-enUS.json.gz" "$PREP/cards.json"
      [ "$(cat "$PREP/cards-prep.code")" = 0 ] || die "从快照准备卡牌夹具失败（见 $PREP/cards-prep.stderr）"
    fi
  fi
}

if [ "$LIST_ONLY" = 1 ]; then
  PREP='<OUT>/_prep'
  log "用例（id / 判定 / 命令）："
  cases
  exit 0
fi

[ -x "$HEAVY" ] || die "找不到 heavy.sh：$HEAVY"
mkdir -p "$PREP" || die "建不了输出目录 $OUT"
log "[xtask-parity] 仓库 $ROOT @ $(git rev-parse --short HEAD 2>/dev/null || echo '?')，输出 $OUT"
if [ -n "$(git status --porcelain -- crates/hm-core/tests/fixtures/appstate.sample.json 2>/dev/null)" ]; then
  log "[xtask-parity] 提示：appstate.sample.json 有未提交改动，两侧都以当前工作区内容为起点"
fi
prepare_xtask
prepare_fixtures
log "[xtask-parity] 开始对跑"
cases

# ── 摘要 ──────────────────────────────────────────────────────────────────────────
total=$((${#PASS[@]} + ${#FAIL[@]}))
log ""
log "== xtask 对拍摘要 =="
log "对拍用例 $total 个：一致 ${#PASS[@]}，差异 ${#FAIL[@]}；信息用例 $((${#INFO_SAME[@]} + ${#INFO_DIFF[@]})) 个（有差异 ${#INFO_DIFF[@]}）"
if [ ${#FAIL[@]} -gt 0 ]; then
  log "差异："
  for line in "${FAIL[@]}"; do log "  - $line"; done
fi
if [ ${#INFO_DIFF[@]} -gt 0 ]; then
  log "信息（异常输入，不计入退出码）："
  for line in "${INFO_DIFF[@]}"; do log "  - $line"; done
fi
log "明细：$OUT/<用例 id>/{js,xt}.{stdout,stderr,code}、*.diff"
if [ ${#FAIL[@]} -gt 0 ]; then exit 1; fi
exit 0
