# syntax=docker/dockerfile:1

FROM node:24-trixie-slim AS assets
WORKDIR /src
COPY package.json package-lock.json .npmrc ./
RUN npm ci --no-audit --no-fund
COPY vite.config.ts tsconfig.json components.json ./
COPY resources resources
COPY public public
RUN npm run build

FROM rust:1.100-trixie AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
# Builds the dependencies alone first, so that this layer stays cached until Cargo.lock changes.
RUN mkdir src \
    && echo 'fn main() {}' > src/main.rs \
    && touch src/lib.rs \
    && cargo build --release --locked \
    && rm -rf src
COPY database database
COPY src src
# build.rs runs again, because above it found no migrations yet.
RUN touch build.rs src/main.rs src/lib.rs && cargo build --release --locked

FROM debian:trixie-slim AS clients
ARG MYSQL_KEY=BCA43417C3B485DD128EC6D4B7B3B788A8D3785C
ARG PGDG_KEY=B97B0AFCAA1A47F044F244A07FCC7D46ACCC4CF8
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gpg \
    && rm -rf /var/lib/apt/lists/*
RUN mkdir -p /etc/apt/keyrings \
    && curl -fsSL https://repo.mysql.com/RPM-GPG-KEY-mysql-2025 | gpg --dearmor -o /etc/apt/keyrings/mysql.gpg \
    && curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc | gpg --dearmor -o /etc/apt/keyrings/pgdg.gpg \
    && gpg --show-keys --with-colons /etc/apt/keyrings/mysql.gpg | grep -q "^fpr:::::::::${MYSQL_KEY}:" \
    && gpg --show-keys --with-colons /etc/apt/keyrings/pgdg.gpg | grep -q "^fpr:::::::::${PGDG_KEY}:" \
    && echo "deb [signed-by=/etc/apt/keyrings/pgdg.gpg] http://apt.postgresql.org/pub/repos/apt trixie-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list
# MySQL's own client can't be installed next to MariaDB's, which claims the same names, so only its two
# programs are taken. Oracle builds them for Debian 13 on amd64 only.
RUN echo "deb [signed-by=/etc/apt/keyrings/mysql.gpg] https://repo.mysql.com/apt/debian trixie mysql-8.4-lts" \
        > /etc/apt/sources.list.d/mysql.list \
    && apt-get update \
    && cd /tmp \
    && apt-get download mysql-community-client-core \
    && dpkg-deb -x mysql-community-client-core_*.deb /tmp/mysql \
    && install -D -t /opt/mysql/bin /tmp/mysql/usr/bin/mysql /tmp/mysql/usr/bin/mysqldump

FROM rclone/rclone:1.76.1@sha256:62dae32d3bf7a5d665b6bdb184ae8a154f94a4ef3481de0172d9f25768166134 AS rclone

FROM debian:trixie-slim
COPY --from=clients /etc/apt/keyrings/pgdg.gpg /etc/apt/keyrings/pgdg.gpg
COPY --from=clients /etc/apt/sources.list.d/pgdg.list /etc/apt/sources.list.d/pgdg.list
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        mariadb-client \
        openssh-client \
        postgresql-client-19 \
        tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --user-group --create-home --uid 10001 layer8
COPY --from=rclone /usr/local/bin/rclone /usr/local/bin/rclone
COPY --from=clients /opt/mysql/bin/ /usr/local/bin/
COPY --from=server /src/target/release/layer8 /usr/local/bin/layer8

WORKDIR /app
COPY --from=assets /src/public public
COPY resources/views resources/views
COPY lang lang
RUN mkdir -p storage/app storage/logs && chown -R layer8:layer8 storage

USER layer8
ENV APP_NAME=Layer8 \
    APP_ENV=production \
    APP_DEBUG=false \
    SESSION_DRIVER=database \
    CACHE_STORE=database \
    SERVER_HOST=0.0.0.0 \
    SERVER_PORT=8000 \
    LOG_CHANNEL=stderr
EXPOSE 8000
CMD ["layer8"]
