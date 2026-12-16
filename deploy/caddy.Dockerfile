# Caddy with the built frontend inside. Building it into the image (rather than mounting
# frontend/build) means the server needs no Node, and `up -d --build` is a complete update.
FROM node:24-slim AS build
WORKDIR /app
COPY frontend/package.json frontend/package-lock.json frontend/.npmrc ./
RUN npm ci
COPY frontend ./
RUN npm run build

FROM caddy:2
COPY deploy/Caddyfile /etc/caddy/Caddyfile
COPY --from=build /app/build /srv
