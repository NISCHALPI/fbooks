# Caddy with the built frontend inside. Building it into the image (rather than mounting
# frontend/build) means the server needs no Node, and `up -d --build` is a complete update.
#
# The build stage runs on the building machine's own architecture: its output is plain static files.
# So cross-building this image (`--platform`) needs no emulation for this stage.
FROM --platform=$BUILDPLATFORM node:24-slim AS build
WORKDIR /app
COPY frontend/package.json frontend/package-lock.json frontend/.npmrc ./
RUN npm ci
COPY frontend ./
RUN npm run build

FROM caddy:2
COPY deploy/Caddyfile /etc/caddy/Caddyfile
COPY --from=build /app/build /srv
# The upload limit here is one MiB above the server's, so that the server is the one to refuse.
CMD ["sh", "-c", "FBOOKS_CADDY_MAX_UPLOAD_MIB=$(( ${FBOOKS_MAX_UPLOAD_FILE_MB:-100} + 1 )) exec caddy run --config /etc/caddy/Caddyfile --adapter caddyfile"]
