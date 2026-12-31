FROM vgpu3d-builder
ENV RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    LIBCLANG_PATH=/usr/lib/llvm-19/lib
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev && rm -rf /var/lib/apt/lists/* && \
    curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.0 --target x86_64-pc-windows-gnu && \
    rustup component add rustfmt clippy && \
    rustc --version && cargo --version && \
    cargo install bindgen-cli --version 0.72.1 --locked && \
    chmod -R a+rwX /opt/rustup /opt/cargo
