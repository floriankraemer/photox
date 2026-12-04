CARGO  ?= cargo
DOCKER ?= docker
LINUX_IMAGE := photox-linux-builder
DOCKERFILE := docker/Dockerfile
RUN_LINUX = $(DOCKER) run --rm -v "$(CURDIR)":/workspace -w /workspace -v photox-cargo-registry:/usr/local/cargo/registry $(LINUX_IMAGE)

.PHONY: gui test lint fmt check linux-image test-container build-windows clean

## Build and start the viewer: make gui ARGS=photo.jpg
gui:
	$(CARGO) run --release -p px-gui -- $(ARGS)

test:
	$(CARGO) test --workspace

lint:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

fmt:
	$(CARGO) fmt --all

check:
	$(CARGO) fmt --all --check
	$(MAKE) lint test

linux-image:
	$(DOCKER) build --target linux-builder -t $(LINUX_IMAGE) -f $(DOCKERFILE) .

## fmt, clippy and tests inside the Linux image (no Rust needed on the host)
test-container: linux-image
	$(RUN_LINUX) sh -c 'cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && xvfb-run -a cargo test --workspace'

## dist/windows/photox.exe cross-built with mingw-w64
build-windows:
	$(DOCKER) buildx build --target windows-artifact -f $(DOCKERFILE) --output type=local,dest=dist/ .

clean:
	$(CARGO) clean
	rm -rf dist
