# syntax=docker/dockerfile:1
# Front Door container image (M10).
# Build:  docker build -t frontdoor:0.1.0 .
# Run:    docker run --rm -p 25565:25565 \
#           -v $PWD/frontdoor.toml:/etc/frontdoor/frontdoor.toml:ro \
#           -v $PWD/tokens:/etc/frontdoor/tokens:ro \
#           -v frontdoor-state:/var/lib/frontdoor frontdoor:0.1.0
# The config is entirely yours: mount it at /etc/frontdoor/frontdoor.toml.

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --home-dir /var/lib/frontdoor \
      --create-home frontdoor \
 && mkdir -p /etc/frontdoor /opt/frontdoor \
 && chown -R frontdoor:frontdoor /var/lib/frontdoor
COPY --from=build /src/target/release/frontdoor /usr/local/bin/frontdoor
COPY profiles.json /opt/frontdoor/profiles.json
COPY examples/frontdoor.toml /opt/frontdoor/frontdoor.example.toml
USER frontdoor
WORKDIR /opt/frontdoor
ENTRYPOINT ["/usr/local/bin/frontdoor"]
CMD ["--config", "/etc/frontdoor/frontdoor.toml"]
