#!/bin/sh
# Container health check: does the server answer GET /health?
#
# The address comes from SKWAD_SERVER_BIND, so no port is written here. A
# server with a certificate is asked over https; its own certificate is
# self-signed by default, hence -k. /health answers 200 with a JSON report
# even when a check is degraded (for example, models not yet placed), so this
# only says the process is up. Read the report itself for what is wrong:
#   docker compose exec skwad-server skwad-server doctor
set -eu

bind="${SKWAD_SERVER_BIND:?SKWAD_SERVER_BIND is not set}"
port="${bind##*:}"
scheme=http
if [ -n "${SKWAD_SERVER_TLS_CERT:-}" ]; then
  scheme=https
fi

exec curl --fail --silent --show-error --insecure --max-time 5 --output /dev/null \
  "${scheme}://127.0.0.1:${port}/health"
