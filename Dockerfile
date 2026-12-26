# Um Dockerfile, duas imagens: `--target hub` e `--target agent`.
# O docker-compose.yml já escolhe o target certo para cada serviço.

# ---- frontend (SvelteKit -> ficheiros estáticos) ----
FROM node:22-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---- editor do mapa (homelab-diagram, já compilado) ----
FROM alpine:3 AS diagram
COPY scripts/diagram.sh /diagram.sh
COPY web/diagram /ours
RUN sh /diagram.sh /out/diagram /ours

# ---- binários Rust ----
FROM rust:1-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# As caches guardam as dependências entre builds: só a 1.ª compilação é demorada.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p othrys-hub -p othrys-agent \
    && mkdir -p /out && cp target/release/othrys-hub target/release/othrys-agent /out/

# ---- imagem do hub ----
FROM gcr.io/distroless/cc-debian12 AS hub
COPY --from=rust /out/othrys-hub /usr/local/bin/othrys-hub
COPY --from=web /web/build /web
COPY --from=diagram /out/diagram /web/diagram
ENV OTHRYS_WEB_DIR=/web \
    OTHRYS_DATA=/data \
    OTHRYS_BIND=0.0.0.0:7780
EXPOSE 7780
ENTRYPOINT ["/usr/local/bin/othrys-hub"]

# ---- imagem do agente ----
# Debian slim (e não distroless) porque o terminal do nó usa o `nsenter` do util-linux,
# e o smartctl (smartmontools) lê a saúde dos discos.
FROM debian:bookworm-slim AS agent
RUN apt-get update \
    && apt-get install -y --no-install-recommends smartmontools \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rust /out/othrys-agent /usr/local/bin/othrys-agent
ENTRYPOINT ["/usr/local/bin/othrys-agent"]
