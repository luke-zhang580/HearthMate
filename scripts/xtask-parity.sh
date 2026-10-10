#!/usr/bin/env bash
# scripts/xtask-parity.sh —— JS 脚本与 `cargo xtask` 逐任务对跑（r13-xtask ④）
#
# 每个用例把同一组参数分别交给 `node scripts/<脚本>.mjs` 与构建好的 xtask 二进制各跑一次（同一 cwd：
# 仓库根），比较退出码、stdout、stderr 是否逐字节相同；声明了产出文件的用例，再逐字节比两侧的产出。
# 结尾打印差异摘要；两侧原始输出、退出码与 diff -u 落在输出目录 <OUT>/<用例 id>/。
#
# 机器负载：**每一步单独经全机锁脚本（HM_HEAVY）排队**——构建 xtask 一次、读 target 目录一次、准备卡牌夹具一次，
# 之后每个用例的 JS 一侧、xtask 一侧各排一次；不整段持锁，别的重型任务可以在两步之间插队。
# 锁脚本负责限 node 堆（本脚本不管）；没设 HM_HEAVY 就不加锁，直接跑。
#
# 用法：
#   scripts/xtask-parity.sh                 # 全部用例
#   scripts/xtask-parity.sh golden lint     # 只跑 id 含 golden 或 lint 的用例
#   scripts/xtask-parity.sh --list          # 只列用例，不跑
# 环境变量：
#   HM_HEAVY=<path>        重型任务的全机锁脚本（HEAVY=<path> 是同义的旧名，HM_HEAVY 优先）；没设就不加锁，直接跑；
#                          设了但不可执行即报错退出（2）。与 scripts/pre-push.sh 同一个变量
#   XTASK_BIN=<path>       直接用这个 xtask 二进制（跳过构建；须是本检出构建的）
#   HM_PARITY_OUT=<dir>    输出目录（缺省 ${TMPDIR:-/tmp}/xtask-parity-<时间戳>-<pid>）
#   HM_PARITY_CARDS=<file> build-genpool / build-rule-fixture 用的卡牌 JSON 数组（HearthstoneJSON 形状）；
#                          缺省从 data/cards-snapshot-enUS.json.gz 取 .cards（快照不带卡牌文本，genpool 只覆盖到
#                          「全部跳过」的报表路径）
#
# 退出码：0 = 全部「对拍」「报错」用例两侧一致；1 = 有差异或某一侧没跑起来；2 = 准备步骤失败。
# 「信息」用例（异常输入：缺参数值、未知参数；r10 验收已列「异常输入差异」）只打印差异，不计入退出码。
# 「报错」用例（r14-xtask-port）：JS 一侧以未捕获异常失败（stderr 是 V8 的栈），xtask 一侧打印
# `[xtask <任务>] <正文>`——比退出码、stdout、产出，stderr 只要求「xtask 报错行之前的内容是 JS stderr 的开头」且
# 「JS stderr 里含 `Error: <同一段正文>`」（r14-xtask-verify 起也认 `AssertionError [ERR_ASSERTION]: <正文>` 一类
# 带错误码的写法：node:assert 抛的是它），计入退出码。
# 「自动」用例（r14-xtask-verify）：结果取决于检出状态（如本检出有没有构建产物）——JS 一侧退出 0 按「对拍」比，
# 否则按「报错」比，计入退出码。
#
# 用例选项（run_case）：--file <产出>（见下）；--env K=V / --unset K（两侧同样设 / 删环境变量）；
# --sandbox <模板目录>（两侧各在模板的一份新拷贝里跑，拷贝放在同一路径 <OUT>/<id>/sandbox，跑完挪到
# js.sandbox / xt.sandbox——两侧看到的绝对路径相同；xtask 一侧去掉 CARGO_MANIFEST_DIR、按 cwd 找仓库根，模板里有
# Cargo.toml 与 xtask/Cargo.toml 两个空标记）；--tree <沙箱内相对路径>（两侧跑完后该目录逐字节比，diff -r）。
#
# 不跑的路径：cross-win / build-sidecar 的正常路径（真编译 Windows 目标）、notices 写盘模式（调 cargo-about
# 改写 THIRD-PARTY-NOTICES.txt）——只对跑它们动手之前就退出的参数校验分支。build-ui 不真编译：PATH 前面放一个
# 假 trunk（<OUT>/_prep/bin/trunk，只打印收到的工作目录 / 参数 / 相关环境变量后按要求退出）。stage-tauri 在沙箱里
# 用假产物树（dist/{renderer,shared} 与 crates/hm-ui/dist）跑，不需要先构建。gen-contract-fixture 会改写
# crates/hm-core/tests/fixtures/appstate.sample.json：每一侧跑完立刻收走产出并还原原文件。
set -uo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
HEAVY=${HM_HEAVY:-${HEAVY:-}}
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
else
  OUT=${TMPDIR:-/tmp}/xtask-parity-$(date +%Y%m%d-%H%M%S)-$$
fi
PREP=$OUT/_prep

PASS=()
FAIL=()
# 「报错」用例与「对拍」用例同样计入 PASS / FAIL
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

# 经锁脚本跑一条命令（单独排一次锁；没设 HM_HEAVY 就直接跑）。
heavy() {
  if [ -n "$HEAVY" ]; then
    "$HEAVY" "$@"
  else
    "$@"
  fi
}

# 经锁脚本跑一步（单独排一次锁）：命令自己的 stdout / stderr / 退出码分别落到 <前缀>.stdout / .stderr /
# .code。锁脚本自己的「等待锁」提示打在本脚本的 stderr 上，不混进被比对的输出。
heavy_capture() {
  local prefix=$1
  shift
  rm -f "$prefix.code"
  heavy bash -c 'p=$1; shift; "$@" >"$p.stdout" 2>"$p.stderr"; echo $? >"$p.code"' _ "$prefix" "$@"
  local rc=$?
  if [ ! -s "$prefix.code" ]; then
    printf '[xtask-parity] 锁脚本 / 命令退出 %s，没有拿到命令退出码（被 OOM 杀 / 拿锁失败？）\n' "$rc" >>"$prefix.stderr"
    echo '?' >"$prefix.code"
  fi
}

# diff -u 的改动行数（去掉两行文件头）。
changed_lines() {
  tail -n +3 "$1" | grep -c '^[-+]'
}

# run_case <id> <compare|error|auto|info> <JS 脚本> <xtask 任务> [选项…] -- [参数…]
#
# --file：该用例会写出的文件（相对仓库根或绝对路径）。跑之前先备份原文件；每一侧跑完立刻把产出收进
# <OUT>/<id>/<js|xt>.files/<序号>，再还原原文件（原来没有就删掉），所以两侧看到的起点相同、仓库不留痕。
# --env / --unset / --sandbox / --tree：见文件头。
run_case() {
  local id=$1 mode=$2 script=$3 task=$4
  shift 4
  local files=() sets=() unsets=() trees=() sandbox=''
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    case "$1" in
      --file)
        files+=("$2")
        shift 2
        ;;
      --env)
        sets+=("$2")
        shift 2
        ;;
      --unset)
        unsets+=("$2")
        shift 2
        ;;
      --sandbox)
        sandbox=$2
        shift 2
        ;;
      --tree)
        trees+=("$2")
        shift 2
        ;;
      *) die "run_case $id：未知选项 $1" ;;
    esac
  done
  [ "${1:-}" = "--" ] && shift
  local args=("$@")
  selected "$id" || return 0
  if [ "$LIST_ONLY" = 1 ]; then
    local extra='' kv
    [ -n "$sandbox" ] && extra+=" [沙箱 ${sandbox##*/}]"
    for kv in "${sets[@]}"; do
      [ ${#kv} -gt 40 ] && kv="${kv:0:37}…"
      extra+=" [$kv]"
    done
    [ ${#unsets[@]} -gt 0 ] && extra+=" [unset ${unsets[*]}]"
    printf '  %-30s %-7s node scripts/%s ⇄ xtask %s %s%s\n' "$id" "$mode" "$script" "$task" "${args[*]}" "$extra"
    return 0
  fi

  local dir=$OUT/$id i side f u pre
  mkdir -p "$dir/backup" "$dir/js.files" "$dir/xt.files"
  for i in "${!files[@]}"; do
    if [ -e "${files[$i]}" ]; then cp -p "${files[$i]}" "$dir/backup/$i"; fi
  done
  for side in js xt; do
    # env 前缀：沙箱（同一路径的新拷贝、xtask 按 cwd 找仓库根）→ 删 → 设
    pre=(env)
    if [ -n "$sandbox" ]; then
      rm -rf "$dir/sandbox" "$dir/$side.sandbox"
      cp -a "$sandbox" "$dir/sandbox"
      pre+=(-C "$dir/sandbox" -u CARGO_MANIFEST_DIR)
    fi
    for u in "${unsets[@]}"; do pre+=(-u "$u"); done
    pre+=("${sets[@]}")
    if [ "$side" = js ]; then
      heavy_capture "$dir/js" "${pre[@]}" node "scripts/$script" "${args[@]}"
    else
      heavy_capture "$dir/xt" "${pre[@]}" "$XTASK" "$task" "${args[@]}"
    fi
    if [ -n "$sandbox" ]; then mv "$dir/sandbox" "$dir/$side.sandbox"; fi
    for i in "${!files[@]}"; do
      f=${files[$i]}
      if [ -e "$f" ]; then cp -p "$f" "$dir/$side.files/$i"; fi
      if [ -e "$dir/backup/$i" ]; then cp -p "$dir/backup/$i" "$f"; else rm -f "$f"; fi
    done
  done

  local problems=() cj cx stream a b t n=0 judge=$mode
  cj=$(cat "$dir/js.code")
  cx=$(cat "$dir/xt.code")
  # 「自动」：JS 成功按对拍比，失败按报错比
  if [ "$mode" = auto ]; then
    if [ "$cj" = 0 ]; then judge=compare; else judge=error; fi
  fi
  if [ "$cj" = '?' ] || [ "$cx" = '?' ]; then problems+=("有一侧没跑起来（见 *.stderr）"); fi
  [ "$cj" = "$cx" ] || problems+=("退出码 js=$cj xtask=$cx")
  for stream in stdout stderr; do
    [ "$judge" = error ] && [ "$stream" = stderr ] && continue
    if ! cmp -s "$dir/js.$stream" "$dir/xt.$stream"; then
      diff -u --label "js.$stream" --label "xtask.$stream" "$dir/js.$stream" "$dir/xt.$stream" >"$dir/$stream.diff"
      problems+=("$stream $(changed_lines "$dir/$stream.diff") 行不同")
    fi
  done
  if [ "$judge" = error ]; then
    # xtask：[xtask <任务>] 之前的行（告警）+ 报错正文（去掉前缀）；JS：告警 + V8 栈（含 `Error: <正文>`，
    # node:assert 抛的是 `AssertionError [ERR_ASSERTION]: <正文>`）
    local xt_pre xt_msg js_err
    xt_pre=$(awk '/^\[xtask [^]]*\] /{exit} {print}' "$dir/xt.stderr")
    xt_msg=$(awk 'f{print; next} /^\[xtask [^]]*\] /{sub(/^\[xtask [^]]*\] /, ""); f=1; print}' "$dir/xt.stderr")
    js_err=$(cat "$dir/js.stderr")
    [ "$cj" != 0 ] || problems+=("报错用例 JS 一侧没有失败")
    if [ -z "$xt_msg" ]; then
      problems+=("xtask 一侧 stderr 没有 [xtask …] 报错行")
    elif [[ "$js_err" != *"Error: $xt_msg"* && "$js_err" != *"Error ["*"]: $xt_msg"* ]]; then
      problems+=("JS 的 stderr 里找不到「Error: <xtask 报错正文>」（或 AssertionError [ERR_ASSERTION]: …）")
    fi
    [[ "$js_err" == "$xt_pre"* ]] || problems+=("报错之前的 stderr（告警）不同")
  fi
  for t in "${trees[@]}"; do
    n=$((n + 1))
    a=$dir/js.sandbox/$t
    b=$dir/xt.sandbox/$t
    if [ ! -e "$a" ] && [ ! -e "$b" ]; then continue; fi
    if [ ! -e "$a" ] || [ ! -e "$b" ]; then
      problems+=("产出树 $t 只有一侧有")
    elif ! diff -r "$a" "$b" >"$dir/tree$n.diff" 2>&1; then
      problems+=("产出树 $t 有 $(grep -c '' "$dir/tree$n.diff") 行差异（tree$n.diff）")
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
  local version root_commit
  version=$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' package.json | head -n 1)
  root_commit=$(git rev-list --max-parents=0 HEAD | tail -n 1)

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
  # R13-X7：基线无预算文件（取仓库的根提交）→ 明说跳过并记一条预警；预算副本悄悄放宽主窗 step → 相对 HEAD 逐处报改动
  run_case ui-size-base-missing compare check-ui-size.mjs ui-size -- --dist "$PREP/ui-dist-ok" --base "$root_commit"
  run_case ui-size-base-loose compare check-ui-size.mjs ui-size -- \
    --dist "$PREP/ui-dist-ok" --budget "$PREP/ui-budget-loose.json" --base HEAD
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

  # build-ui（r14-xtask-port）：PATH 前面是假 trunk；默认清掉会影响参数的环境变量，各用例再单独设
  local stub="PATH=$PREP/bin:$PATH"
  local clean=(--unset RUSTFLAGS --unset CARGO_ENCODED_RUSTFLAGS --unset HM_UI_TARGET_DIR --env CI=)
  run_case build-ui-release compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" --
  run_case build-ui-dev compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" -- --dev
  run_case build-ui-flags compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" -- --locked --force --bogus
  run_case build-ui-measure compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" -- --measure --locked
  run_case build-ui-ci-locked compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" --env CI=true --
  run_case build-ui-ci-false compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" --env CI=FALSE --
  run_case build-ui-rustflags compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env "RUSTFLAGS=  -C debuginfo=0  -C opt-level=1 " --
  run_case build-ui-encoded-rustflags compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env "CARGO_ENCODED_RUSTFLAGS=-Ca"$'\x1f'"-Cb" --env RUSTFLAGS=-Cignored --
  run_case build-ui-encoded-empty compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env CARGO_ENCODED_RUSTFLAGS= --env RUSTFLAGS=-Cignored --
  run_case build-ui-target-dir compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env HM_UI_TARGET_DIR=/tmp/hm-ui-target-parity -- --dev
  run_case build-ui-homes compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env CARGO_HOME=rel/../cargo-home --env RUSTUP_HOME= --
  run_case build-ui-trunk-fails compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" --env STUB_TRUNK_EXIT=3 --
  run_case build-ui-trunk-signal compare build-ui.mjs build-ui --env "$stub" "${clean[@]}" \
    --env STUB_TRUNK_SIGNAL=TERM --
  # 找不到 trunk：PATH 只留 node 所在目录（那里若恰好也有 trunk 就不跑这条，免得真编译）
  local node_dir
  node_dir=$(dirname "$(command -v node)")
  if [ ! -e "$node_dir/trunk" ]; then
    run_case build-ui-no-trunk compare build-ui.mjs build-ui --env "PATH=$node_dir" "${clean[@]}" --
  fi
  run_case build-ui-ts-skip compare build-ui.mjs build-ui --sandbox "$PREP/sb-ts" --
  run_case build-ui-ts-force compare build-ui.mjs build-ui --sandbox "$PREP/sb-ts" --env "$stub" "${clean[@]}" -- --force

  # stage-tauri（r14-xtask-port）：沙箱里的假产物树；成功路径比 dist/tauri 整棵，失败路径按「报错」比
  run_case stage-wasm compare stage-tauri-frontend.mjs stage-tauri --sandbox "$PREP/sb-stage" --tree dist/tauri --
  run_case stage-wasm-minified compare stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-min" --tree dist/tauri --
  run_case stage-republish compare stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-republish" --tree dist/tauri --
  run_case stage-ts-main compare stage-tauri-frontend.mjs stage-tauri --sandbox "$PREP/sb-stage-ts" --tree dist/tauri --
  run_case stage-stale-warn compare stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-stale" --tree dist/tauri --
  run_case stage-no-ts-build error stage-tauri-frontend.mjs stage-tauri --sandbox "$PREP/sb-stage-no-ts" --tree dist/tauri --
  run_case stage-no-ui-build error stage-tauri-frontend.mjs stage-tauri --sandbox "$PREP/sb-stage-no-ui" --tree dist/tauri --
  run_case stage-bad-import error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-bad-import" --tree dist/tauri --
  run_case stage-csp-mismatch error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-csp" --tree dist/tauri --
  run_case stage-forbidden error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-forbidden" --tree dist/tauri --
  run_case stage-stale-no-ui error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-stale-no-ui" --tree dist/tauri --
  run_case stage-source-comment info stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-source" --tree dist/tauri --
  # r14-ovl-trial：悬浮层试用页 overlay.html 与悬浮层包随包（成功路径已在上面各用例的整棵比里）；切回 TS 主窗时
  # live 里的根 overlay.html 被清；缺页 / 缺悬浮层样式 / 引导脚本不带 data-entry / 悬浮层页 CSP 走样即红
  run_case stage-ts-clears-overlay compare stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-ts-ovl" --tree dist/tauri --
  run_case stage-overlay-missing error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-ovl-missing" --tree dist/tauri --
  run_case stage-overlay-no-style error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-ovl-style" --tree dist/tauri --
  run_case stage-overlay-no-entry error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-ovl-entry" --tree dist/tauri --
  run_case stage-overlay-csp error stage-tauri-frontend.mjs stage-tauri \
    --sandbox "$PREP/sb-stage-ovl-csp" --tree dist/tauri --

  # verify-production-build（r14-xtask-verify）：沙箱 = 仓库真源文件（清单 / 版本 / 许可 / 安装器钩子 / data 与 locales 的
  # 版本库文件 / 三份 CSP 源页）+ 假的 TS 产物树与 hm-ui 产物；成功路径比一行输出，失败路径按「报错」比（JS 是
  # AssertionError / Error 的栈）。verify-build-repo 在本检出上跑：有没有构建产物都行（「自动」判定）
  local vb=$PREP/sb-vb
  run_case verify-build-repo auto verify-production-build.mjs verify-production-build --
  run_case verify-build-ok compare verify-production-build.mjs verify-production-build --sandbox "$vb" --
  run_case verify-build-minified compare verify-production-build.mjs verify-production-build --sandbox "$vb-minified" --
  run_case verify-build-dev-comment compare verify-production-build.mjs verify-production-build --sandbox "$vb-dev" --
  run_case verify-build-ts-main compare verify-production-build.mjs verify-production-build --sandbox "$vb-ts-main" --
  local v
  for v in no-git lock-version snapshot-big hooks forbidden notices-stale missing-product zombie bad-import \
    html-entry dist-main main-url csp-src csp-host csp-overlay-src csp-dist inline-script no-ui no-overlay-page \
    no-overlay-pkg overlay-not-wasm glue-no-default; do
    run_case "verify-build-$v" error verify-production-build.mjs verify-production-build --sandbox "$vb-$v" --
  done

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
    heavy_capture "$PREP/metadata" cargo metadata --format-version 1 --no-deps
    local target_dir
    target_dir=$(grep -o '"target_directory":"[^"]*"' "$PREP/metadata.stdout" | head -n 1 | sed 's/^"target_directory":"//; s/"$//')
    [ -n "$target_dir" ] || die "cargo metadata 读不出 target_directory（见 $PREP/metadata.stderr）"
    # 构建与拷贝在同一次持锁里做，之后只用拷贝：target 目录常被多个检出共用（共享的 CARGO_TARGET_DIR），
    # 别的检出在两步之间构建 xtask 会覆盖 debug/xtask——r15 门禁曾因此后半程用了 r14 的二进制
    log "[xtask-parity] 构建 xtask 并拷贝到 $PREP/xtask（经 HM_HEAVY 锁脚本）"
    heavy bash -c 'cargo build -p xtask && cp "$1/debug/xtask" "$2"' _ "$target_dir" "$PREP/xtask" || die "cargo build -p xtask 失败"
    XTASK=$PREP/xtask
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
  # R13-X7：只改主窗 step（25000 → 50000）的副本——自检照过，--base HEAD 应报 packages.main.step 被改动
  sed '0,/"step": 25000,/s//"step": 50000,/' crates/hm-ui/size-budget.json >"$PREP/ui-budget-loose.json"
  grep -q '"step": 50000,' "$PREP/ui-budget-loose.json" || die "准备 ui-budget-loose.json 失败（预算文件里没有 \"step\": 25000）"
  prepare_ui_fixtures
  prepare_verify_fixtures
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

# build-ui / stage-tauri 的夹具（r14-xtask-port）：假 trunk 与沙箱模板 <PREP>/sb-*。
# 沙箱 = 最小仓库骨架：两个仓库根标记、scripts/ 下受控的 .mjs、tauri.conf.json（主窗 WASM 或改成 TS）。
make_sandbox() {
  local sb=$1 main=${2:-wasm}
  rm -rf "$sb"
  mkdir -p "$sb/xtask" "$sb/crates/hm-app" "$sb/crates/hm-ui"
  : >"$sb/Cargo.toml"
  : >"$sb/xtask/Cargo.toml"
  git ls-files -z -- 'scripts/*.mjs' | xargs -0 cp --parents -t "$sb"
  if [ "$main" = ts ]; then
    sed '0,/"url": "index.html"/s//"url": "renderer\/index.html"/' crates/hm-app/tauri.conf.json \
      >"$sb/crates/hm-app/tauri.conf.json"
    grep -q '"url": "renderer/index.html"' "$sb/crates/hm-app/tauri.conf.json" || die "沙箱 $sb 改不了主窗 url"
  else
    cp crates/hm-app/tauri.conf.json "$sb/crates/hm-app/tauri.conf.json"
  fi
}

# TS 两棵产物树（只要求结构：两份带 CSP 的入口页、能解析的相对 import、shared 里该跳过的件）
fake_ts_dist() {
  local d=$1/dist
  mkdir -p "$d/renderer/js" "$d/renderer/styles" "$d/renderer/assets/skins" "$d/shared/contract"
  cp src/renderer/index.html src/renderer/overlay.html "$d/renderer/"
  printf "import { start } from './app.js';\nstart();\n" >"$d/renderer/js/app.entry.js"
  printf "import { t } from '../../shared/i18n.js';\nexport function start() {\n  return t;\n}\n" >"$d/renderer/js/app.js"
  printf "import { t } from '../../shared/i18n.js';\nvoid t;\n" >"$d/renderer/js/overlay.entry.js"
  printf 'body{}\n' >"$d/renderer/styles/main.css"
  printf 'jpg' >"$d/renderer/assets/skins/texture-1.jpg"
  printf '{"type":"module"}\n' >"$d/shared/package.json"
  printf "export * from './contract/types.js';\nexport const t = 1;\n" >"$d/shared/i18n.js"
  printf 'export declare const t: number;\n' >"$d/shared/i18n.d.ts"
  printf '{}' >"$d/shared/i18n.js.map"
  printf '{}' >"$d/shared/.tsbuildinfo"
  printf 'export const TYPES = 1;\n' >"$d/shared/contract/types.js"
  printf 'export const VECTORS = [];\n' >"$d/shared/contract/vectors.js"
}

# hm-ui 产物（trunk 形状）：<页面写法> quoted = 带引号（debug 档不压缩的形状）、minified = release 去引号、
# source = crates/hm-ui/index.html 原文（含 HTML 注释）插入引导脚本。悬浮层页一律是 crates/hm-ui/overlay.html 原文
# （trunk copy-file 原样拷，r14-ovl-trial 起随包并自检）
fake_ui_dist() {
  local d=$1/crates/hm-ui/dist style=$2 csp js=hm-ui-0123456789abcdef.js wasm=hm-ui-0123456789abcdef_bg.wasm
  csp=$(sed -n 's/.*content="\([^"]*default-src[^"]*\)".*/\1/p' crates/hm-ui/index.html | head -n 1)
  [ -n "$csp" ] || die "读不出 crates/hm-ui/index.html 的 CSP"
  mkdir -p "$d/styles" "$d/assets/skins" "$d/fixtures" "$d/samples" "$d/locales" "$d/snippets/hm-ui-1" "$d/.stage"
  if [ "$style" = minified ]; then
    printf '<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content="%s" http-equiv=Content-Security-Policy><title>HearthMate</title><link href=data:, rel=icon><script data-hm-boot data-js=/%s data-wasm=/%s src=/boot.js type=module></script><link crossorigin href=/%s integrity=sha384-x rel=modulepreload><link as=fetch crossorigin href=/%s rel=preload type=application/wasm></head><body></body></html>' \
      "$csp" "$js" "$wasm" "$js" "$wasm" >"$d/index.html"
  elif [ "$style" = source ]; then
    sed "s#</head>#<script type=\"module\" src=\"/boot.js\" data-hm-boot data-js=\"/$js\" data-wasm=\"/$wasm\"></script><link rel=\"modulepreload\" href=\"/$js\" crossorigin></head>#" \
      crates/hm-ui/index.html >"$d/index.html"
  else
    printf '<!doctype html>\n<html lang="zh-CN">\n  <head>\n    <meta charset="utf-8" />\n    <meta\n      http-equiv="Content-Security-Policy"\n      content="%s"\n    />\n    <link rel="stylesheet" href="./styles/tokens.css" />\n    <script type="module" src="/boot.js" data-hm-boot data-js="/%s" data-wasm="/%s"></script>\n    <link rel="modulepreload" href="/%s" crossorigin>\n  </head>\n  <body></body>\n</html>\n' \
      "$csp" "$js" "$wasm" "$js" >"$d/index.html"
  fi
  printf '// boot\n' >"$d/boot.js"
  printf 'export { initSync, __wbg_init as default };\n' >"$d/$js"
  printf '\0asm' >"$d/$wasm"
  local f
  for f in tokens components-main main components-overlay overlay; do printf ':root{}\n' >"$d/styles/$f.css"; done
  printf '<svg></svg>\n' >"$d/icons.svg"
  printf 'jpg' >"$d/assets/skins/texture-1.jpg"
  cp crates/hm-ui/overlay.html "$d/overlay.html"
  printf 'export { initSync, __wbg_init as default };\n' >"$d/hm-ui-overlay.js"
  printf '\0asm' >"$d/hm-ui-overlay_bg.wasm"
  printf '{}' >"$d/fixtures/deck-frame.json"
  printf '{}' >"$d/samples/appstate.sample.json"
  printf '{}' >"$d/locales/zh-CN.json"
  printf '// inline\n' >"$d/snippets/hm-ui-1/inline0.js"
  printf '' >"$d/.stage/leftover.js"
}

prepare_ui_fixtures() {
  # 假 trunk：打印工作目录、参数、三个相关环境变量（\x1f 显示成 |），按 STUB_TRUNK_SIGNAL / STUB_TRUNK_EXIT 退出
  mkdir -p "$PREP/bin"
  cat >"$PREP/bin/trunk" <<'STUB'
#!/bin/sh
printf 'stub-trunk cwd=%s\n' "$(pwd)"
printf 'stub-trunk argv=%s\n' "$*"
for k in CARGO_TARGET_DIR RUSTFLAGS CARGO_ENCODED_RUSTFLAGS; do
  if v=$(printenv "$k"); then :; else v='<unset>'; fi
  printf 'stub-trunk %s=%s\n' "$k" "$(printf '%s' "$v" | tr '\037' '|')"
done
if [ -n "${STUB_TRUNK_SIGNAL:-}" ]; then kill -s "$STUB_TRUNK_SIGNAL" $$; fi
exit "${STUB_TRUNK_EXIT:-0}"
STUB
  chmod +x "$PREP/bin/trunk"

  make_sandbox "$PREP/sb-ts" ts

  make_sandbox "$PREP/sb-stage"
  fake_ts_dist "$PREP/sb-stage"
  fake_ui_dist "$PREP/sb-stage" quoted

  make_sandbox "$PREP/sb-stage-min"
  fake_ts_dist "$PREP/sb-stage-min"
  fake_ui_dist "$PREP/sb-stage-min" minified

  # 已有上一次的装配：旧入口页、旧 hm-ui 产物、残骸（要被覆盖 / 清掉）
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-republish"
  mkdir -p "$PREP/sb-stage-republish/dist/tauri/renderer/js"
  printf 'old-index' >"$PREP/sb-stage-republish/dist/tauri/renderer/index.html"
  printf 'old-wasm-index' >"$PREP/sb-stage-republish/dist/tauri/index.html"
  printf 'old-wasm-overlay' >"$PREP/sb-stage-republish/dist/tauri/overlay.html"
  printf 'old' >"$PREP/sb-stage-republish/dist/tauri/hm-ui-fedcba9876543210_bg.wasm"
  printf 'stale' >"$PREP/sb-stage-republish/dist/tauri/renderer/js/stale.js"

  # 主窗页是源码原文：注释里的「内联 <script type="module">」会被入口正则当成脚本（只看两侧是否同样处理）
  make_sandbox "$PREP/sb-stage-source"
  fake_ts_dist "$PREP/sb-stage-source"
  fake_ui_dist "$PREP/sb-stage-source" source

  make_sandbox "$PREP/sb-stage-ts" ts
  fake_ts_dist "$PREP/sb-stage-ts"
  fake_ui_dist "$PREP/sb-stage-ts" quoted

  # 源比产物新：hm-ui 的 src 与 icons.svg 新于主窗页，契约 src 旧于主窗页（只告警前两项）
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-stale"
  mkdir -p "$PREP/sb-stage-stale/crates/hm-ui/src" "$PREP/sb-stage-stale/crates/hm-contract/src" \
    "$PREP/sb-stage-stale/src/renderer"
  printf '// lib\n' >"$PREP/sb-stage-stale/crates/hm-ui/src/lib.rs"
  printf '// lib\n' >"$PREP/sb-stage-stale/crates/hm-contract/src/lib.rs"
  printf '<svg></svg>\n' >"$PREP/sb-stage-stale/src/renderer/icons.svg"
  touch -d '2026-01-01 00:00:00' "$PREP/sb-stage-stale/crates/hm-ui/dist/index.html"
  touch -d '2026-01-02 00:00:00' "$PREP/sb-stage-stale/crates/hm-ui/src/lib.rs" \
    "$PREP/sb-stage-stale/src/renderer/icons.svg"
  touch -d '2025-12-31 00:00:00' "$PREP/sb-stage-stale/crates/hm-contract/src/lib.rs"

  # 失败路径：没跑 TS 构建 / 没跑 build:ui / 解析不到的 import / CSP 对不上宿主 / 混进 sourcemap /
  # 告警之后再失败（源新于产物 + 主窗页缺引导脚本）
  make_sandbox "$PREP/sb-stage-no-ts"
  fake_ui_dist "$PREP/sb-stage-no-ts" quoted
  make_sandbox "$PREP/sb-stage-no-ui"
  fake_ts_dist "$PREP/sb-stage-no-ui"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-bad-import"
  printf "export { gone } from './gone.js';\n" >>"$PREP/sb-stage-bad-import/dist/renderer/js/app.js"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-csp"
  sed -i "s/'wasm-unsafe-eval'//" "$PREP/sb-stage-csp/crates/hm-ui/dist/index.html"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-forbidden"
  printf '{}' >"$PREP/sb-stage-forbidden/dist/renderer/js/app.js.map"
  cp -a "$PREP/sb-stage-stale" "$PREP/sb-stage-stale-no-ui"
  sed -i 's#<script type="module" src="/boot.js"[^>]*></script>##' \
    "$PREP/sb-stage-stale-no-ui/crates/hm-ui/dist/index.html"
  touch -d '2026-01-01 00:00:00' "$PREP/sb-stage-stale-no-ui/crates/hm-ui/dist/index.html"

  # r14-ovl-trial：TS 主窗回退时 live 里上一次装配的根 overlay.html / 悬浮层包要被清；缺悬浮层页 / 缺悬浮层样式 /
  # 引导脚本不带 data-entry / 悬浮层页 CSP 走样（只换 meta 那处：节首注释里也写着 'wasm-unsafe-eval'）
  cp -a "$PREP/sb-stage-ts" "$PREP/sb-stage-ts-ovl"
  mkdir -p "$PREP/sb-stage-ts-ovl/dist/tauri"
  printf 'old-wasm-overlay' >"$PREP/sb-stage-ts-ovl/dist/tauri/overlay.html"
  printf 'old-glue' >"$PREP/sb-stage-ts-ovl/dist/tauri/hm-ui-overlay.js"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-ovl-missing"
  rm "$PREP/sb-stage-ovl-missing/crates/hm-ui/dist/overlay.html"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-ovl-style"
  rm "$PREP/sb-stage-ovl-style/crates/hm-ui/dist/styles/components-overlay.css"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-ovl-entry"
  sed -i '/data-entry="overlay"/d' "$PREP/sb-stage-ovl-entry/crates/hm-ui/dist/overlay.html"
  grep -q 'data-entry' "$PREP/sb-stage-ovl-entry/crates/hm-ui/dist/overlay.html" && die "沙箱 sb-stage-ovl-entry 删不掉 data-entry"
  cp -a "$PREP/sb-stage" "$PREP/sb-stage-ovl-csp"
  sed -i "s/script-src 'self' 'wasm-unsafe-eval'/script-src 'self' 'unsafe-eval'/" \
    "$PREP/sb-stage-ovl-csp/crates/hm-ui/dist/overlay.html"
  grep -q "script-src 'self' 'unsafe-eval'" "$PREP/sb-stage-ovl-csp/crates/hm-ui/dist/overlay.html" ||
    die "沙箱 sb-stage-ovl-csp 改不了悬浮层页 CSP"
}

# verify-production-build 的夹具（r14-xtask-verify）：沙箱模板 <PREP>/sb-vb 与它的各个变体 <PREP>/sb-vb-<名>。

# TS 两棵树（批 5 删）：源码树只看 .ts 文件名（.d.ts 与 shared/generated/ 不产 .js），产物树一一对应；两份宿主页取
# src/renderer 的真页（只引各自的入口脚本）；相对 import 含静态 from / 副作用 import / 动态 import()，都能原样落到文件
fake_verify_ts_build() {
  local sb=$1 f
  for f in shared/i18n shared/contract/types shared/generated/AppState renderer/src/app.entry renderer/src/app \
    renderer/src/overlay.entry renderer/src/overlay; do
    mkdir -p "$(dirname "$sb/src/$f")"
    printf 'export {};\n' >"$sb/src/$f.ts"
  done
  printf 'export {};\n' >"$sb/src/shared/env.d.ts"
  printf 'export {};\n' >"$sb/src/renderer/src/types.d.ts"
  mkdir -p "$sb/dist/shared/contract" "$sb/dist/renderer/js" "$sb/dist/renderer/styles"
  cp src/renderer/index.html src/renderer/overlay.html "$sb/dist/renderer/"
  printf "import { start } from './app.js';\nstart();\n" >"$sb/dist/renderer/js/app.entry.js"
  printf "import { t } from '../../shared/i18n.js';\nimport './overlay.js';\nexport const start = () => t;\n" \
    >"$sb/dist/renderer/js/app.js"
  printf "import { mount } from './overlay.js';\nmount();\n" >"$sb/dist/renderer/js/overlay.entry.js"
  printf "export const mount = () => import('../../shared/i18n.js');\n" >"$sb/dist/renderer/js/overlay.js"
  for f in tokens components-main components-overlay main overlay; do
    printf ':root{}\n' >"$sb/dist/renderer/styles/$f.css"
  done
  printf '{"type":"module"}\n' >"$sb/dist/shared/package.json"
  printf "export * from './contract/types.js';\nexport const t = 1;\n" >"$sb/dist/shared/i18n.js"
  printf 'export declare const t: number;\n' >"$sb/dist/shared/i18n.d.ts"
  printf '{}' >"$sb/dist/shared/i18n.js.map"
  printf 'export const TYPES = 1;\n' >"$sb/dist/shared/contract/types.js"
}

# hm-ui 产物（两个入口页 + 两个包 + 样式 / 图标 / 纹理）：<主窗页写法> quoted = 带引号、minified = release 去引号、
# dev = trunk dev 档（源码页原样保留 HTML 注释、注入引导脚本，另加一段写着字面 <script> 的说明注释）。悬浮层页取
# crates/hm-ui/overlay.html 原文（trunk copy-file 原样拷）
fake_verify_ui_dist() {
  local d=$1/crates/hm-ui/dist style=$2 csp js=hm-ui-0123456789abcdef.js wasm=hm-ui-0123456789abcdef_bg.wasm f
  csp=$(sed -n 's/.*content="\([^"]*default-src[^"]*\)".*/\1/p' crates/hm-ui/index.html | head -n 1)
  [ -n "$csp" ] || die "读不出 crates/hm-ui/index.html 的 CSP"
  rm -rf "$d"
  mkdir -p "$d/styles" "$d/assets/skins" "$d/fixtures" "$d/locales"
  case "$style" in
    minified)
      printf '<!doctype html><html lang=zh-CN><meta charset=utf-8><meta content="%s" http-equiv=Content-Security-Policy><title>HearthMate</title><link href=data:, rel=icon><script data-hm-boot data-js=/%s data-wasm=/%s src=/boot.js type=module></script><link crossorigin href=/%s integrity=sha384-x rel=modulepreload><link as=fetch crossorigin href=/%s rel=preload type=application/wasm></head><body></body></html>' \
        "$csp" "$js" "$wasm" "$js" "$wasm" >"$d/index.html"
      ;;
    dev)
      {
        printf '<!-- 说明：trunk 默认注入内联 <script type="module">，这里改成外链 -->\n'
        sed "s#</head>#<script type=\"module\" src=\"/boot.js\" data-hm-boot data-js=\"/$js\" data-wasm=\"/$wasm\"></script><link rel=\"modulepreload\" href=\"/$js\" crossorigin></head>#" \
          crates/hm-ui/index.html
      } >"$d/index.html"
      grep -q 'data-hm-boot' "$d/index.html" || die "dev 档主窗页没注入引导脚本（crates/hm-ui/index.html 没有 </head>？）"
      ;;
    *)
      printf '<!doctype html>\n<html lang="zh-CN">\n  <head>\n    <meta charset="utf-8" />\n    <meta\n      http-equiv="Content-Security-Policy"\n      content="%s"\n    />\n    <link rel="stylesheet" href="./styles/tokens.css" />\n    <script type="module" src="/boot.js" data-hm-boot data-js="/%s" data-wasm="/%s"></script>\n    <link rel="modulepreload" href="/%s" crossorigin>\n  </head>\n  <body></body>\n</html>\n' \
        "$csp" "$js" "$wasm" "$js" >"$d/index.html"
      ;;
  esac
  cp crates/hm-ui/overlay.html "$d/overlay.html"
  printf '// boot\n' >"$d/boot.js"
  printf 'export { initSync, __wbg_init as default };\n' >"$d/$js"
  printf 'export { initSync, __wbg_init as default };\n' >"$d/hm-ui-overlay.js"
  printf '\0asm\001' >"$d/$wasm"
  printf '\0asm\001' >"$d/hm-ui-overlay_bg.wasm"
  for f in tokens components-main main components-overlay overlay; do printf ':root{}\n' >"$d/styles/$f.css"; done
  printf '<svg></svg>\n' >"$d/icons.svg"
  printf 'jpg' >"$d/assets/skins/texture-1.jpg"
  printf '{}' >"$d/fixtures/overlay-replay.ndjson"
  printf '{}' >"$d/locales/zh-CN.json"
}

# 沙箱模板：受控脚本 + verify 读的仓库真文件 + 假产物；data / locales 进沙箱自己的版本库索引（git ls-files 走真路径），
# 另放一个未跟踪的草稿 data/archetypes.draft.json（有 git 时不该进核对；no-git 变体里退回整目录扫描就会报它）
make_verify_sandbox() {
  local sb=$1 hooks f
  make_sandbox "$sb"
  hooks=$(sed -n 's/.*"installerHooks": *"\([^"]*\)".*/\1/p' crates/hm-app/tauri.conf.json | head -n 1)
  [ -n "$hooks" ] || die "读不出 tauri.conf.json 的 installerHooks"
  for f in Cargo.toml Cargo.lock package.json package-lock.json LICENSE NOTICE THIRD-PARTY-NOTICES.txt \
    "crates/hm-app/$hooks" src/renderer/index.html crates/hm-ui/index.html crates/hm-ui/overlay.html; do
    mkdir -p "$(dirname "$sb/$f")"
    cp "$f" "$sb/$f" || die "准备沙箱 $sb 时缺 $f"
  done
  git ls-files -z -- data locales | xargs -0 cp --parents -t "$sb"
  fake_verify_ts_build "$sb"
  fake_verify_ui_dist "$sb" quoted
  { git -c init.defaultBranch=parity init -q "$sb" && git -C "$sb" add -- data locales; } ||
    die "沙箱 $sb 建版本库索引失败"
  printf '{}\n' >"$sb/data/archetypes.draft.json"
}

# 从模板拷一份变体，打印它的路径
verify_variant() {
  local to=$PREP/sb-vb-$1
  rm -rf "$to"
  cp -a "$PREP/sb-vb" "$to"
  printf '%s' "$to"
}

prepare_verify_fixtures() {
  local s hooks js=hm-ui-0123456789abcdef.js
  hooks=$(sed -n 's/.*"installerHooks": *"\([^"]*\)".*/\1/p' crates/hm-app/tauri.conf.json | head -n 1)
  make_verify_sandbox "$PREP/sb-vb"
  # 通过：release 去引号的主窗页；dev 档带注释的主窗页；TS 主窗（没有 hm-ui 产物也不看）
  s=$(verify_variant minified) && fake_verify_ui_dist "$s" minified
  s=$(verify_variant dev) && fake_verify_ui_dist "$s" dev
  s=$(verify_variant ts-main)
  sed -i '0,/"url": "index.html"/s//"url": "renderer\/index.html"/' "$s/crates/hm-app/tauri.conf.json"
  grep -q '"url": "renderer/index.html"' "$s/crates/hm-app/tauri.conf.json" || die "改不了 ts-main 变体的主窗 url"
  rm -rf "$s/crates/hm-ui/dist"
  # 失败：清单 / 快照 / 安装器 / 随包资源 / 声明
  s=$(verify_variant no-git) && rm -rf "$s/.git"
  s=$(verify_variant lock-version)
  sed -i '0,/"version": "[^"]*"/s//"version": "0.0.0-parity"/' "$s/package-lock.json"
  s=$(verify_variant snapshot-big) && truncate -s 4M "$s/data/cards-snapshot-zhCN.json.gz"
  s=$(verify_variant hooks) && sed -i 's/NSIS_HOOK_POSTUNINSTALL/NSIS_HOOK_PARITY/g' "$s/crates/hm-app/$hooks"
  s=$(verify_variant forbidden) && printf '// test\n' >"$s/data/rules/x.test.js"
  s=$(verify_variant notices-stale)
  printf '\n[[package]]\nname = "zzz-parity"\nversion = "0.0.1"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n' \
    >>"$s/Cargo.lock"
  # 失败：TS 产物树（缺文件 / 多余文件 / 解析不到的 import / 宿主页引错入口 / 残留 dist/main）
  s=$(verify_variant missing-product) && rm -f "$s/dist/renderer/js/overlay.js"
  s=$(verify_variant zombie) && printf 'export {};\n' >"$s/dist/shared/stale.js"
  s=$(verify_variant bad-import) && printf "import './gone';\n" >>"$s/dist/renderer/js/app.js"
  s=$(verify_variant html-entry) && sed -i 's#\./js/app\.entry\.js#./js/app.js#' "$s/dist/renderer/index.html"
  s=$(verify_variant dist-main) && mkdir -p "$s/dist/main"
  # 失败：主窗开关取值不认识（plain Error）、三份 CSP 不同源、hm-ui 产物
  s=$(verify_variant main-url)
  sed -i '0,/"url": "index.html"/s//"url": "wasm\/index.html"/' "$s/crates/hm-app/tauri.conf.json"
  s=$(verify_variant csp-src) && sed -i "s/script-src 'self' 'wasm-unsafe-eval';/script-src 'self';/" \
    "$s/crates/hm-ui/index.html"
  s=$(verify_variant csp-host) && sed -i 's# https://asset\.localhost;#;#' "$s/crates/hm-app/tauri.conf.json"
  s=$(verify_variant csp-overlay-src) && sed -i "s/script-src 'self' 'wasm-unsafe-eval';/script-src 'self';/" \
    "$s/crates/hm-ui/overlay.html"
  s=$(verify_variant csp-dist) && sed -i "s/form-action 'none'/form-action 'self'/" "$s/crates/hm-ui/dist/index.html"
  s=$(verify_variant inline-script) && sed -i 's#</head>#<script>window.x = 1;</script></head>#' \
    "$s/crates/hm-ui/dist/index.html"
  s=$(verify_variant no-ui) && rm -rf "$s/crates/hm-ui/dist"
  s=$(verify_variant no-overlay-page) && rm -f "$s/crates/hm-ui/dist/overlay.html"
  s=$(verify_variant no-overlay-pkg) && rm -f "$s/crates/hm-ui/dist/hm-ui-overlay.js" "$s/crates/hm-ui/dist/hm-ui-overlay_bg.wasm"
  s=$(verify_variant overlay-not-wasm) && printf '<!doctype html>\n' >"$s/crates/hm-ui/dist/hm-ui-overlay_bg.wasm"
  s=$(verify_variant glue-no-default) && printf 'export function init() {}\n' >"$s/crates/hm-ui/dist/$js"
  # 变体确实改到了（sed 没命中时两侧都会通过，「报错」用例就失去意义）
  for s in csp-src csp-host csp-overlay-src csp-dist; do
    cmp -s "$PREP/sb-vb/$(verify_changed_file "$s")" "$PREP/sb-vb-$s/$(verify_changed_file "$s")" &&
      die "verify 变体 $s 没改到 $(verify_changed_file "$s")"
  done
  return 0
}

# 变体改的是哪个文件（只给 sed 改的几个变体用，自检用）
verify_changed_file() {
  case "$1" in
    csp-src) printf 'crates/hm-ui/index.html' ;;
    csp-host) printf 'crates/hm-app/tauri.conf.json' ;;
    csp-overlay-src) printf 'crates/hm-ui/overlay.html' ;;
    csp-dist) printf 'crates/hm-ui/dist/index.html' ;;
  esac
}

if [ "$LIST_ONLY" = 1 ]; then
  PREP='<OUT>/_prep'
  log "用例（id / 判定 / 命令）："
  cases
  exit 0
fi

[ -z "$HEAVY" ] || [ -x "$HEAVY" ] || die "HM_HEAVY 指定的锁脚本不存在或不可执行：$HEAVY"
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
