#!/usr/bin/env bash
set -euo pipefail

arch=${1:?expected amd64 or arm64}
case "$arch" in amd64|arm64) ;; *) exit 1 ;; esac
version=$(bash ci/version.sh)
image="mymedia-organizer:v$version"
docker build -t "$image" \
  --label "org.opencontainers.image.version=$version" \
  --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" \
  --label "org.opencontainers.image.source=https://github.com/guangl/mymedia-organizer" \
  --label "org.opencontainers.image.licenses=Apache-2.0" .
test "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$image")" = "linux/$arch"

id=$(docker run -d --pull=never --cap-drop ALL -p 127.0.0.1::8792 --read-only "$image")
trap 'docker rm -f "$id" >/dev/null' EXIT
for file in LICENSE NOTICE THIRD_PARTY.md; do
  docker exec "$id" cat "/usr/share/doc/mymedia-organizer/$file" | cmp - "$file"
done
url="http://$(docker port "$id" 8792/tcp)"
request=(curl -sS --max-time 10 --retry 5 --retry-connrefused)
"${request[@]}" -f -H 'Connect-Protocol-Version: 1' \
  --json '{"template":"{title}","fields":{"title":"Film"}}' \
  "$url/mymedia.organizer.v1.OrganizerService/Plan" | jq -e '.path == "Film"' >/dev/null

mkdir -p dist
docker save "$image" | gzip -1 > "dist/mymedia-organizer-$version-linux-$arch.tar.gz"
