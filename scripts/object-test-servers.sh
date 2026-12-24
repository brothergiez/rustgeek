#!/bin/sh
# Starts MinIO, Azurite and a GCS emulator for the object storage tests:
#
#   eval "$(scripts/object-test-servers.sh)"
#   cargo test -p rustgeek-objects --all-features
#
# Remove them with `scripts/object-test-servers.sh stop`.
set -eu

names="geek-minio geek-azurite geek-gcs"
network=geek-objects
docker rm -f $names >/dev/null 2>&1 || true
docker network rm "$network" >/dev/null 2>&1 || true
[ "${1:-}" = stop ] && exit 0

docker network create "$network" >/dev/null

docker run -d --name geek-minio --network "$network" -p 127.0.0.1:59000:9000 \
    -e MINIO_ROOT_USER=geek -e MINIO_ROOT_PASSWORD=geeksecret \
    minio/minio server /data >/dev/null
docker run -d --name geek-azurite --network "$network" -p 127.0.0.1:51000:10000 \
    mcr.microsoft.com/azure-storage/azurite \
    azurite-blob --blobHost 0.0.0.0 --blobPort 10000 --skipApiVersionCheck >/dev/null
# object_store writes with the GCS XML API. The upstream fake-gcs-server image
# does not serve those routes; this build does.
docker run -d --name geek-gcs --network "$network" -p 127.0.0.1:54443:4443 \
    tustvold/fake-gcs-server -scheme http -port 4443 -backend memory \
    -public-host 127.0.0.1:54443 >/dev/null

ready() {
    url=$1
    i=0
    while [ "$i" -lt 40 ]; do
        if curl -fsS "$url" >/dev/null 2>&1; then
            return 0
        fi
        i=$((i + 1))
        sleep 1
    done
    echo "timed out waiting for $url" >&2
    return 1
}

ready http://127.0.0.1:59000/minio/health/live
ready http://127.0.0.1:54443/storage/v1/b
# Azurite answers with an auth error once the blob port is up.
i=0
while [ "$i" -lt 40 ]; do
    if curl -sS -o /dev/null -w '%{http_code}' http://127.0.0.1:51000/devstoreaccount1 | grep -Eq '403|400|409'; then
        break
    fi
    i=$((i + 1))
    sleep 1
done
if [ "$i" -eq 40 ]; then
    echo "timed out waiting for Azurite" >&2
    exit 1
fi

docker run --rm --network "$network" --entrypoint /bin/sh minio/mc -c '
    mc alias set local http://geek-minio:9000 geek geeksecret >/dev/null
    mc mb --ignore-existing local/geek-test >/dev/null
'

curl -fsS -X POST "http://127.0.0.1:54443/storage/v1/b" \
    -H "Content-Type: application/json" \
    -d '{"name":"geek-test"}' >/dev/null || true

python3 - <<'PY'
import base64, datetime, hashlib, hmac, urllib.error, urllib.request

account = "devstoreaccount1"
key = base64.b64decode(
    "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw=="
)
container = "geek-test"
date = datetime.datetime.now(datetime.timezone.utc).strftime("%a, %d %b %Y %H:%M:%S GMT")
version = "2020-10-02"
string_to_sign = "\n".join(
    [
        "PUT",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        f"x-ms-date:{date}",
        f"x-ms-version:{version}",
        f"/{account}/{account}/{container}",
        "restype:container",
    ]
)
signature = base64.b64encode(
    hmac.new(key, string_to_sign.encode(), hashlib.sha256).digest()
).decode()
request = urllib.request.Request(
    f"http://127.0.0.1:51000/{account}/{container}?restype=container",
    method="PUT",
    headers={
        "x-ms-date": date,
        "x-ms-version": version,
        "Authorization": f"SharedKey {account}:{signature}",
    },
)
try:
    urllib.request.urlopen(request)
except urllib.error.HTTPError as error:
    if error.code != 409:
        raise
PY

cat <<'EOF'
export RUSTGEEK_TEST_S3_ENDPOINT=http://127.0.0.1:59000
export RUSTGEEK_TEST_S3_BUCKET=geek-test
export RUSTGEEK_TEST_S3_ACCESS_KEY=geek
export RUSTGEEK_TEST_S3_SECRET_KEY=geeksecret
export RUSTGEEK_TEST_S3_REGION=us-east-1
export RUSTGEEK_TEST_AZURE_ENDPOINT=http://127.0.0.1:51000/devstoreaccount1
export RUSTGEEK_TEST_AZURE_ACCOUNT=devstoreaccount1
export RUSTGEEK_TEST_AZURE_KEY='Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw=='
export RUSTGEEK_TEST_AZURE_CONTAINER=geek-test
export RUSTGEEK_TEST_GCS_URL=http://127.0.0.1:54443
export RUSTGEEK_TEST_GCS_BUCKET=geek-test
EOF
