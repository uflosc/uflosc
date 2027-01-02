# SPDX-License-Identifier: AGPL-3.0-or-later
# The image of the management layer: `uflosc serve`, with the designer in it, and the command line. The agents are not in
# it – they belong on the hosts and in the machines (nix/). CI builds it for each architecture on a machine of its own.
# How to run it: deploy/compose.yaml, docs/server.md.

# The designer. Install scripts of dependencies do not run.
FROM docker.io/library/node:26.11.1-trixie-slim@sha256:193fe51b64e77981119c98c2002c9e32a70e2f006fb4d25068ce0558998917f0 AS web
RUN npm install --global --ignore-scripts --no-audit --no-fund pnpm@12.13.0
WORKDIR /src/web
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
COPY api/commands.json /src/api/
RUN pnpm build

FROM docker.io/library/rust:1.99.1-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake g++ make && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY api api
COPY crates crates
COPY --from=web /src/crates/uflosc-api/web crates/uflosc-api/web
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p uflosc && cp target/release/uflosc /uflosc
# Where the cloud is kept: a new volume takes the owner of the folder it is mounted on.
RUN mkdir /data

# distroless publishes no version tags; the digest pins the nonroot image of 2026-10-23, as kernoid's does.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:83b9b50586253821cf63ffcec87d3d94265a093ad30da232039af962dd8f4edf
LABEL org.opencontainers.image.title="uflosc" \
      org.opencontainers.image.description="One way to run every machine and every cloud – the management layer" \
      org.opencontainers.image.source="https://github.com/uflosc/uflosc" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"
COPY --from=build /uflosc /usr/local/bin/uflosc
# The licences of what others made and is in the program and the web app; what the base has in it brings its own.
COPY LICENSE crates/uflosc/licenses.txt /usr/share/doc/uflosc/
COPY web/public/licenses.txt /usr/share/doc/uflosc/web-app-licenses.txt
COPY --from=build --chown=65532:65532 --chmod=700 /data /data
VOLUME /data
EXPOSE 18110 18111
# What the server ends on, after the requests it has.
STOPSIGNAL SIGINT
ENTRYPOINT ["/usr/local/bin/uflosc"]
CMD ["serve", "--data", "/data", "--config", "/etc/uflosc/uflosc.toml"]
