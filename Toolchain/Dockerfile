# syntax=docker/dockerfile:1.7
# Exile OS x86-64 validation/build environment.
# Ubuntu Noble dated image tag; Rust and Zig are pinned below.
FROM --platform=linux/amd64 ubuntu:noble-20261024.1

ARG DEBIAN_FRONTEND=noninteractive
ARG RUST_TOOLCHAIN=1.91.1
ARG RUST_TARGET=x86_64-unknown-none
ARG ZIG_VERSION=0.15.2
ARG ZIG_SHA256=02aa270f183da276e5b5920b1dac44a63f1a49e55050ebde3aecc9eb82f93239

ENV DEBIAN_FRONTEND=${DEBIAN_FRONTEND} \
    RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    RUSTUP_TOOLCHAIN=${RUST_TOOLCHAIN} \
    PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    CARGO_INCREMENTAL=0 \
    CARGO_TERM_COLOR=always

SHELL ["/bin/bash", "-o", "pipefail", "-c"]

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        binutils \
        build-essential \
        ca-certificates \
        clang \
        cmake \
        curl \
        e2fsprogs \
        file \
        genext2fs \
        git \
        grub-common \
        grub-pc-bin \
        jq \
        libgmp-dev \
        libmpc-dev \
        libmpfr-dev \
        libpixman-1-dev \
        libslirp-dev \
        make \
        mtools \
        nasm \
        ninja-build \
        ovmf \
        pkg-config \
        python3 \
        python3-pip \
        python3-venv \
        qemu-system-arm \
        qemu-system-x86 \
        qemu-utils \
        rsync \
        texinfo \
        unzip \
        xorriso \
        xz-utils \
        zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*

# Install rustup, then the exact compiler, components and freestanding target
# required by Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/toolchain.pin.
RUN mkdir -p "${CARGO_HOME}/bin" "${RUSTUP_HOME}" \
    && curl --proto '=https' --tlsv1.2 --retry 5 --retry-connrefused -fsSLo /tmp/rustup-init https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init \
    && chmod +x /tmp/rustup-init \
    && /tmp/rustup-init -y --no-modify-path --default-toolchain none \
    && rustup toolchain install "${RUST_TOOLCHAIN}" --profile minimal --component rustfmt --component clippy --target "${RUST_TARGET}" \
    && rustc --version | grep -F "rustc ${RUST_TOOLCHAIN} " \
    && rm -f /tmp/rustup-init

# Zig is downloaded from the official release endpoint and checksum-verified.
RUN curl --proto '=https' --tlsv1.2 --retry 5 --retry-connrefused -fsSLo /tmp/zig.tar.xz \
        "https://ziglang.org/download/${ZIG_VERSION}/zig-x86_64-linux-${ZIG_VERSION}.tar.xz" \
    && echo "${ZIG_SHA256}  /tmp/zig.tar.xz" | sha256sum --check --status \
    && mkdir -p /opt/zig \
    && tar -xJf /tmp/zig.tar.xz --strip-components=1 -C /opt/zig \
    && ln -s /opt/zig/zig /usr/local/bin/zig \
    && test "$(zig version)" = "${ZIG_VERSION}" \
    && rm -f /tmp/zig.tar.xz

RUN cat > /usr/local/bin/exile-toolchain-check <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
expected_rust="${EXILE_EXPECTED_RUSTC:-1.91.1}"
expected_target="${EXILE_EXPECTED_RUST_TARGET:-x86_64-unknown-none}"
expected_zig="${EXILE_EXPECTED_ZIG:-0.15.2}"
rustc --version | grep -F "rustc ${expected_rust} "
test "$(zig version)" = "${expected_zig}"
sysroot="$(rustc --print sysroot)"
test -d "${sysroot}/lib/rustlib/${expected_target}/lib"
for tool in gcc ld objcopy clang qemu-system-x86_64 qemu-system-aarch64 grub-mkrescue xorriso mformat; do
    command -v "${tool}" >/dev/null
done
test -d /usr/share/OVMF
python3 --version
printf 'Exile toolchain: PASS (rustc %s, target %s, zig %s)\n' "${expected_rust}" "${expected_target}" "${expected_zig}"
EOF

RUN chmod +x /usr/local/bin/exile-toolchain-check && exile-toolchain-check

WORKDIR /workspace
CMD ["exile-toolchain-check"]
