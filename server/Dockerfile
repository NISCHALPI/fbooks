# The fbooks server. Built by Compose from this folder; dev.sh uses Dockerfile.dev instead.
#
# Both stages are the same Debian release, so the program finds the C library it was built for.
FROM rust:1.100-slim-trixie AS build
WORKDIR /src
# Build from the committed query data: there is no database during a build.
ENV SQLX_OFFLINE=true
COPY Cargo.toml Cargo.lock ./
COPY .sqlx ./.sqlx
COPY migrations ./migrations
COPY seed ./seed
COPY terms.md ./
COPY src ./src
# The cache mounts keep downloaded and compiled libraries between builds.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && cp target/release/fbooks /usr/local/bin/fbooks

FROM debian:trixie-slim
# poppler reads uploaded PDFs, prlimit (util-linux) keeps it within limits, rsync is used by the
# backup scripts, and without ca-certificates sign-in can't reach GitHub or Google.
RUN apt-get update \
    && apt-get install -y --no-install-recommends poppler-utils util-linux rsync ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/fbooks /usr/local/bin/fbooks
# A new volume mounted on /data copies this ownership.
RUN useradd --system --uid 10001 --no-create-home fbooks && mkdir /data && chown fbooks /data
USER fbooks
EXPOSE 8000
CMD ["fbooks"]
