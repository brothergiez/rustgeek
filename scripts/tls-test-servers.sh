#!/bin/sh
# Starts PostgreSQL, MySQL and Redis that accept only TLS, with certificates from
# a throwaway authority, for the TLS integration tests:
#
#   eval "$(scripts/tls-test-servers.sh)"
#   cargo test -p rustgeek-postgres -p rustgeek-mysql -p rustgeek-redis
#
# Remove them with `scripts/tls-test-servers.sh stop`.
set -eu

names="rustgeek-tls-pg rustgeek-tls-mysql rustgeek-tls-redis"
docker rm -f $names >/dev/null 2>&1 || true
[ "${1:-}" = stop ] && exit 0

certs=${TMPDIR:-/tmp}/rustgeek-tls
rm -rf "$certs"
mkdir -p "$certs"
(
    cd "$certs"
    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=ForgeApi test CA" \
        -addext "basicConstraints=critical,CA:TRUE" \
        -addext "keyUsage=critical,keyCertSign" \
        -keyout ca.key -out ca.crt
    openssl req -newkey rsa:2048 -nodes -subj "/CN=localhost" \
        -keyout server.key -out server.csr
    printf 'subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' >server.ext
    openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
        -days 2 -extfile server.ext -out server.crt
    # The servers run as their own users. These keys protect nothing.
    chmod 755 .
    chmod 644 ./*
) >/dev/null 2>&1

docker run -d --name rustgeek-tls-pg -p 127.0.0.1:55433:5432 -v "$certs:/certs:ro" \
    -e POSTGRES_PASSWORD=forge --entrypoint sh postgres:17-alpine -c '
        cp /certs/server.crt /certs/server.key /var/lib/postgresql/
        chown postgres /var/lib/postgresql/server.*
        chmod 600 /var/lib/postgresql/server.key
        exec docker-entrypoint.sh postgres -c ssl=on \
            -c ssl_cert_file=/var/lib/postgresql/server.crt \
            -c ssl_key_file=/var/lib/postgresql/server.key' >/dev/null

docker run -d --name rustgeek-tls-mysql -p 127.0.0.1:53307:3306 -v "$certs:/certs:ro" \
    -e MYSQL_ROOT_PASSWORD=forge -e MYSQL_DATABASE=forge_test mysql:8.4 \
    --ssl-ca=/certs/ca.crt --ssl-cert=/certs/server.crt --ssl-key=/certs/server.key \
    --require-secure-transport=ON >/dev/null

docker run -d --name rustgeek-tls-redis -p 127.0.0.1:56381:6379 -v "$certs:/certs:ro" \
    redis:8-alpine redis-server --port 0 --tls-port 6379 --tls-auth-clients no \
    --tls-cert-file /certs/server.crt --tls-key-file /certs/server.key \
    --tls-ca-cert-file /certs/ca.crt >/dev/null

wait_for() {
    tries=0
    until "$@" >/dev/null 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 90 ] || { echo "timed out waiting for: $*" >&2; exit 1; }
        sleep 1
    done
}
# Over TCP, which the servers open only once initialized.
wait_for docker exec rustgeek-tls-pg pg_isready -h 127.0.0.1 -U postgres
wait_for docker exec rustgeek-tls-mysql mysql -h 127.0.0.1 -uroot -pforge -e 'SELECT 1'
wait_for docker exec rustgeek-tls-redis redis-cli --tls --cacert /certs/ca.crt -h localhost ping

cat <<EOF
export RUSTGEEK_TEST_TLS_CA=$certs/ca.crt
export RUSTGEEK_TEST_POSTGRES_TLS_URL=postgres://postgres:forge@localhost:55433/postgres
export RUSTGEEK_TEST_MYSQL_TLS_URL=mysql://root:forge@localhost:53307/forge_test
export RUSTGEEK_TEST_REDIS_TLS_URL=rediss://localhost:56381
EOF
