#!/usr/bin/env bash
set -euo pipefail

tag=$1
archive=$(realpath "$2")
repository=$3
[[ "$repository" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]
test "$(gh repo view "$repository" --json isPrivate --jq .isPrivate)" = false
work=$(mktemp -d)
gh auth setup-git --hostname github.com
gh repo clone "$repository" "$work/package" -- --no-tags
cd "$work/package"
git config user.email '41898282+github-actions[bot]@users.noreply.github.com'
git config user.name 'github-actions[bot]'
if git rev-parse --verify HEAD >/dev/null 2>&1; then
  git switch -C main
else
  git symbolic-ref HEAD refs/heads/main
fi
if git ls-remote --exit-code origin "refs/tags/$tag" >/dev/null; then
  git fetch --depth=1 origin "refs/tags/$tag"
  git switch --detach FETCH_HEAD
  mkdir "$work/expected"
  unzip -q "$archive" -d "$work/expected"
  for item in Package.swift Plugins Sources LICENSE-APACHE LICENSE-MIT; do
    diff -r "$item" "$work/expected/$item"
  done
  exit 0
fi
unzip -oq "$archive"
git add -- Package.swift Plugins Sources LICENSE-APACHE LICENSE-MIT
git commit -m "Release XRackMobile $tag"
git tag "$tag"
git push --atomic origin HEAD:refs/heads/main "refs/tags/$tag"
