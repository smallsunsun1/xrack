#!/usr/bin/env bash
set -euo pipefail

version=$1
archive=$2
work=$(mktemp -d)
export GNUPGHOME="$work/gnupg"
mkdir -m 700 "$GNUPGHOME"
unzip -q "$archive" 'maven/*' -d "$work"
module="io/github/smallsunsun1/xrack-mobile/$version/xrack-mobile-$version"
cd "$work/maven"

files=(.pom .aar -gradle.gradle -sources.jar -javadoc.jar)
status=
for host in repo.maven.apache.org repo1.maven.org; do
  central="https://$host/maven2/$module"
  if status=$(curl -sSL --retry 2 --retry-max-time 30 --max-time 120 \
      -o "$work/existing.aar" -w '%{http_code}' "$central.aar") &&
      [[ "$status" == 200 || "$status" == 404 ]]; then
    break
  fi
  printf 'Maven Central check at %s failed (HTTP %s).\n' "$host" "${status:-000}" >&2
  status=
done
if [[ -z "$status" ]]; then
  printf 'Could not check whether xrack-mobile %s already exists on Maven Central.\n' "$version" >&2
  exit 1
fi
if [[ "$status" == 200 ]]; then
  cmp "$module.aar" "$work/existing.aar"
  for suffix in "${files[@]}"; do
    curl -fsSL --retry 3 -o "$work/existing" "$central$suffix"
    cmp "$module$suffix" "$work/existing"
  done
  exit 0
fi

printf '%s' "$XRACK_MAVEN_SIGNING_KEY" | gpg --batch --import
for suffix in "${files[@]}"; do
  file="$module$suffix"
  test -s "$file"
  printf '%s\n' "$XRACK_MAVEN_SIGNING_PASSPHRASE" |
    gpg --batch --pinentry-mode loopback --passphrase-fd 0 --armor --detach-sign "$file"
  md5sum "$file" | cut -d' ' -f1 > "$file.md5"
  sha1sum "$file" | cut -d' ' -f1 > "$file.sha1"
done
zip -qr "$work/deployment.zip" io

token=$(printf '%s:%s' "$XRACK_MAVEN_USERNAME" "$XRACK_MAVEN_TOKEN" | base64 -w0)
api=https://central.sonatype.com/api/v1/publisher
portal() {
  printf 'header = "Authorization: Bearer %s"\n' "$token" |
    curl --config - --fail-with-body --silent --show-error --max-time 180 "$@"
}
deployment=$(portal -F "bundle=@$work/deployment.zip;type=application/octet-stream" \
    "$api/upload?name=xrack-mobile-$version&publishingType=AUTOMATIC")
if [[ ! "$deployment" =~ ^[a-fA-F0-9-]+$ ]]; then
  printf 'Maven Central did not return a deployment ID.\n' >&2
  exit 1
fi
printf 'Maven Central deployment %s\n' "$deployment"
for attempt in {1..60}; do
  result=$(portal -X POST "$api/status?id=$deployment")
  case $(jq -er '.deploymentState' <<< "$result") in
    PUBLISHED) exit 0 ;;
    FAILED) jq '.errors' <<< "$result"; exit 1 ;;
    *) sleep 20 ;;
  esac
done
printf 'Maven Central deployment %s is still pending.\n' "$deployment" >&2
exit 1
