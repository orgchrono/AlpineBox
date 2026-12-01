FROM debian:bookworm-slim

RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    bash \
    ca-certificates \
    curl \
    device-tree-compiler \
    dosfstools \
    e2fsprogs \
    file \
    git \
    gzip \
    jq \
    kmod \
    parted \
    python3 \
    qemu-user-static \
    rsync \
    tar \
    u-boot-tools \
    wget \
    xz-utils \
    xxd \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /workspace
