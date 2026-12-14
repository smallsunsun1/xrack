#!/usr/bin/env bash
set -euo pipefail

tag=$1
archive=$(realpath "$2")
repository=$3
mode=${4:-publish}
[[ "$mode" == publish || "$mode" == --dry-run ]]
[[ "$repository" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]
curl -fsSL --max-time 20 "https://api.github.com/repos/$repository" | jq -e '.private == false' >/dev/null
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
umask 077
printf '%s\n' "$XRACK_SWIFT_PACKAGE_DEPLOY_KEY" > "$work/deploy-key"
unset XRACK_SWIFT_PACKAGE_DEPLOY_KEY
printf '%s\n' 'github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl' > "$work/known-hosts"
export GIT_SSH_COMMAND="ssh -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o HostKeyAlias=github.com -o UserKnownHostsFile='$work/known-hosts' -i '$work/deploy-key'"
git clone --no-tags "ssh://git@ssh.github.com:443/$repository.git" "$work/package"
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
else
  test "$?" = 2
fi
unzip -oq "$archive"
git add -- Package.swift Plugins Sources LICENSE-APACHE LICENSE-MIT
git commit -m "Release XRackMobile $tag"
git tag "$tag"
if [[ "$mode" == --dry-run ]]; then
  git push --dry-run --atomic origin HEAD:refs/heads/main "refs/tags/$tag"
else
  git push --atomic origin HEAD:refs/heads/main "refs/tags/$tag"
fi
