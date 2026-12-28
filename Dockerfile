# Build and check environment for the Rust under crates/ : ./build check.
# Adapted from the Paranoid standard's starters/rust. Every input is pinned; nothing is fetched
# once the image is built.
#
# The base is what the user's desktops run: programs link against the glibc the host runs.
FROM ubuntu:26.04@sha256:f144425ff09be612d6d9ad965196e9cdc23dae1f42110a8a11a3e9a8198759f7 AS gate

# From a snapshot, so that the same packages come every time. The certificates come first, as it is only
# reached by https; and what can't be fetched is an error, not a warning. squashfs-tools, strace and python3
# are for tests/programs, which judge the programs from outside.
ARG SNAPSHOT=20261016T000000Z
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update --error-on=any \
 && apt-get install -y --no-install-recommends ca-certificates \
 && apt-get update --error-on=any --snapshot "$SNAPSHOT" \
 && apt-get install -y --no-install-recommends --snapshot "$SNAPSHOT" \
      gcc libc6-dev curl git shellcheck python3 squashfs-tools strace \
 && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
ARG RUST=1.99.1 RUSTUP=1.29.2
ARG RUSTUP_SHA256=5be191e8c70a5007074254cb74d78dbfdd25cd5a61c27de7b8e5410122ec24f4
RUN curl -fsSL -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init" \
 && echo "$RUSTUP_SHA256  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --component clippy,rustfmt \
      --default-toolchain "$RUST" \
 && rm /tmp/rustup-init

# The published binaries: minutes faster than building them.
ARG DENY=0.20.2 DENY_SHA256=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
ARG NEXTEST=0.9.146 NEXTEST_SHA256=682c21b777c333e96fd532e114d3a5a894e0729ab88d94c0a9f20f8419695428
RUN cd /tmp \
 && curl -fsSL -o deny.tgz "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY/cargo-deny-$DENY-x86_64-unknown-linux-musl.tar.gz" \
 && curl -fsSL -o nextest.tgz "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-x86_64-unknown-linux-gnu.tar.gz" \
 && printf '%s\n' "$DENY_SHA256  deny.tgz" "$NEXTEST_SHA256  nextest.tgz" | sha256sum -c - \
 && tar xzf deny.tgz --strip-components=1 -C /usr/local/bin "cargo-deny-$DENY-x86_64-unknown-linux-musl/cargo-deny" \
 && tar xzf nextest.tgz -C /usr/local/bin cargo-nextest \
 && rm deny.tgz nextest.tgz

# The standard's own tools. Read each change before moving the commit: the gate wants the review
# in docs/tool-reviews.md (AD-7).
ARG PARANOID_TOOLS_REV=ffae2faebb04f066c1b4bc926e34b473a8d748bf
RUN cargo install --locked --root /usr/local \
      --git https://github.com/odclcslkrpb5k/paranoid-typescript --rev "$PARANOID_TOOLS_REV" \
      panic-sites prove-checks rust-checks \
 && rm -rf /opt/cargo/registry /opt/cargo/git

# What the tests of crates/desktop and crates/dbus ask the same questions: GIO, and a real bus. The
# fonts are for those of crates/app: text must measure the same on every machine. The real ssh and its
# server are for those of crates/serve, and nss-wrapper gives the user that they run as a name.
RUN apt-get update --error-on=any --snapshot "$SNAPSHOT" \
 && apt-get install -y --no-install-recommends --snapshot "$SNAPSHOT" dbus-daemon libglib2.0-bin fonts-liberation \
      openssh-client openssh-server libnss-wrapper desktop-file-utils \
 && rm -rf /var/lib/apt/lists/*

# The packages Cargo.lock names, by their checksums there, kept in the image: the gate has no
# network. Only the manifests are copied in, so this runs again only when they change.
COPY Cargo.toml Cargo.lock /tmp/manifests/
COPY crates/ /tmp/manifests/crates/
RUN cd /tmp/manifests \
 && for m in crates/*/; do mkdir -p "$m/src" && touch "$m/src/lib.rs"; done \
 && cargo vendor --locked --versioned-dirs /opt/vendor > /tmp/config.toml \
 && mv /tmp/config.toml /opt/cargo/config.toml \
 && rm -rf /tmp/manifests /opt/cargo/registry /opt/cargo/git \
 && chmod -R a+rX /opt

ENV CARGO_NET_OFFLINE=true
WORKDIR /src
ENTRYPOINT ["/src/tools/container.sh"]

# Fuzzing: a nightly compiler, as libFuzzer needs its -Z flags, and the packages fuzz/Cargo.lock names.
FROM gate AS fuzz
ARG FUZZ_NIGHTLY=nightly-2026-10-15
ARG SNAPSHOT=20261016T000000Z
RUN apt-get update --error-on=any --snapshot "$SNAPSHOT" \
 && apt-get install -y --no-install-recommends --snapshot "$SNAPSHOT" g++ \
 && rm -rf /var/lib/apt/lists/*
RUN rm /opt/cargo/config.toml \
 && export CARGO_NET_OFFLINE=false \
 && rustup toolchain install "$FUZZ_NIGHTLY" --profile minimal \
 && cargo install --locked --root /usr/local cargo-fuzz@0.13.2
COPY Cargo.toml Cargo.lock /tmp/manifests/
COPY crates/ /tmp/manifests/crates/
COPY fuzz/ /tmp/manifests/fuzz/
RUN cd /tmp/manifests/fuzz \
 && export CARGO_NET_OFFLINE=false \
 && for m in ../crates/*/; do mkdir -p "$m/src" && touch "$m/src/lib.rs"; done \
 && mkdir fuzz_targets && for t in $(sed -n 's/^path = "\(.*\)"$/\1/p' Cargo.toml); do touch "$t"; done \
 && cargo vendor --locked --versioned-dirs /opt/vendor-fuzz > /tmp/config.toml \
 && mv /tmp/config.toml /opt/cargo/config.toml \
 && rm -rf /tmp/manifests /opt/cargo/registry /opt/cargo/git \
 && chmod -R a+rX /opt
ENV FUZZ_NIGHTLY=$FUZZ_NIGHTLY
