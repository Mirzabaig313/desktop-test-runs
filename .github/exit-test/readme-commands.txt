rustup toolchain install 1.101.0
cargo +1.101.0 install framebind-cli --version 0.1.0 --locked
framebind create notes
cd notes
framebind doctor --fix
