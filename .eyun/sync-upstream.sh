#!/usr/bin/env bash
# 把上游两个发布标签之间的改动套到当前逸云分支上，生成一个同步提交。
#
# 用法：.eyun/sync-upstream.sh <新的上游标签>
# 前提：工作区干净；.eyun/upstream-version 记录的旧标签与新标签都已拉取到本地。
#
# 不同步的路径：
#   .github/                           逸云版只保留自己的工作流；GITHUB_TOKEN 也无权推送改动工作流的提交
#   tests/config/ciWorkflow.test.ts    校验上游 ci.yml 的测试，逸云版没有 ci.yml
#   tests/config/releaseSecrets.test.ts 校验上游 release.yml 与其 Apple 签名步骤的测试，
#                                       逸云版工作流文件名不同且不做 macOS/Apple 签名
#
# 退出码：0 成功（或已是该版本）；1 环境或参数错误；2 与逸云改动冲突，需要手动合并。
# 设置 EYUN_CONFLICT_FILE 时，冲突文件列表会写入该文件。
set -euo pipefail

new_tag="${1:?用法: sync-upstream.sh <新的上游标签>}"
cd "$(git rev-parse --show-toplevel)"
old_tag="$(tr -d '[:space:]' < .eyun/upstream-version)"

for tag in "$old_tag" "$new_tag"; do
  if ! git rev-parse -q --verify "refs/tags/$tag^{commit}" >/dev/null; then
    echo "缺少上游标签 $tag，请先拉取。" >&2
    exit 1
  fi
done

if [ "$old_tag" = "$new_tag" ]; then
  echo "已是上游 $new_tag，无需同步。"
  exit 0
fi

if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "工作区有未提交的改动，请先清理。" >&2
  exit 1
fi

patch_file="$(mktemp)"
trap 'rm -f "$patch_file"' EXIT
git diff --binary --full-index "$old_tag" "$new_tag" -- . \
  ':(exclude).github' \
  ':(exclude)tests/config/ciWorkflow.test.ts' \
  ':(exclude)tests/config/releaseSecrets.test.ts' > "$patch_file"

apply_status=0
if [ -s "$patch_file" ]; then
  git apply --3way --index --whitespace=nowarn "$patch_file" || apply_status=$?
fi

lock_conflict=0
if git diff --name-only --diff-filter=U | grep -qx 'src-tauri/Cargo.lock'; then
  # Cargo.lock 冲突时取上游版本，下面再由 cargo 补上逸云额外的依赖
  git checkout "$new_tag" -- src-tauri/Cargo.lock
  lock_conflict=1
fi

conflicts="$(git diff --name-only --diff-filter=U)"
if [ -n "$conflicts" ]; then
  echo "以下文件与逸云改动冲突，需要手动合并：" >&2
  printf '%s\n' "$conflicts" >&2
  if [ -n "${EYUN_CONFLICT_FILE:-}" ]; then
    printf '%s\n' "$conflicts" > "$EYUN_CONFLICT_FILE"
  fi
  exit 2
fi

if [ "$apply_status" -ne 0 ] && [ "$lock_conflict" -eq 0 ]; then
  echo "套用上游改动失败（git apply 退出码 $apply_status）。" >&2
  exit 1
fi

# 让 Cargo.lock 与逸云的 Cargo.toml 一致：只补缺少的依赖，不升级其它依赖
cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1 >/dev/null

printf '%s\n' "$new_tag" > .eyun/upstream-version
git add src-tauri/Cargo.lock .eyun/upstream-version
git commit -q \
  -m "chore(eyun): 同步上游 $new_tag" \
  -m "套用上游 $old_tag..$new_tag 的改动，不含 .github/、tests/config/ciWorkflow.test.ts 与 tests/config/releaseSecrets.test.ts。"
echo "已同步上游 $new_tag：$(git rev-parse --short HEAD)"
