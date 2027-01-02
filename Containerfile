# Baut für den Pi: gleiches Debian (trixie), nativ aarch64
FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libudev-dev libinput-dev libxkbcommon-dev libgbm-dev libdrm-dev \
    libegl-dev libgles-dev libfontconfig-dev libdbus-1-dev libasound2-dev
WORKDIR /src
