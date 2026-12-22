CARGO  ?= cargo
ARGS   ?=
DOCKER ?= docker
DOCKERFILE := docker/Dockerfile
LINUX_IMAGE := photox-linux-builder
MSI_IMAGE := photox-msi-builder
DEB_IMAGE := photox-deb-builder
COUPLING_CRATES := px-core px-thumbs px-app px-gui

# Run as the checkout owner, not root: /workspace is a bind mount and a root
# container would leave target/ and Cargo.lock owned by root on the host.
# HOME is redirected because the image's /root is not writable by this uid.
DOCKER_USER = --user $(shell id -u):$(shell id -g) -e HOME=/tmp
DOCKER_MOUNTS = -v "$(CURDIR)":/workspace -w /workspace -v photox-cargo-registry:/usr/local/cargo/registry
RUN_LINUX = $(DOCKER) run --rm --init $(DOCKER_USER) $(DOCKER_MOUNTS) $(LINUX_IMAGE)

.PHONY: help all debug release gui test coverage-lcov lint coupling audit fmt check linux-image msi-image test-container build build-windows deb msi clean

.DEFAULT_GOAL := help

##@ General

## Show this help
help:
	@awk 'BEGIN { c_head = "\033[1;33m"; c_tgt = "\033[36m"; c_off = "\033[0m" } \
		/^##@/ { printf "\n%s%s%s\n", c_head, substr($$0, 5), c_off; next } \
		/^## / { desc = substr($$0, 4); next } \
		/^[a-zA-Z_-]+:/ { if (desc != "") printf "  %s%-18s%s %s\n", c_tgt, substr($$0, 1, index($$0, ":") - 1), c_off, desc; desc = "" }' \
		$(MAKEFILE_LIST)
	@echo

all: build

##@ Development

## Debug build of the whole workspace
debug:
	$(CARGO) build --workspace

## Optimized build of the whole workspace
release:
	$(CARGO) build --workspace --release

## Build and start the viewer: make gui ARGS=photo.jpg
gui:
	$(CARGO) run --release -p px-gui -- $(ARGS)

##@ Quality

## Run all tests on the host
test:
	$(CARGO) test --workspace

## lcov.info for CI uploads (needs cargo-llvm-cov); egui rendering in px-gui is excluded
coverage-lcov:
	$(CARGO) llvm-cov --workspace --lcov --output-path lcov.info --ignore-filename-regex 'px-gui/'

## Clippy with warnings as errors
lint:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

## Coupling gate (needs cargo-coupling): no module cycles, health grade C or better per crate
coupling:
	@for crate in $(COUPLING_CRATES); do \
		echo "== $$crate"; \
		$(CARGO) coupling --check --no-git --max-critical=0 --max-circular=0 --min-grade=C crates/$$crate/src || exit 1; \
	done

## Known vulnerabilities in Cargo.lock (needs cargo-audit and network access)
audit:
	$(CARGO) audit

## Format all crates
fmt:
	$(CARGO) fmt --all

## Everything CI checks (host)
check:
	$(CARGO) fmt --all --check
	$(MAKE) lint test coupling audit

## fmt, clippy and tests inside the Linux image (no Rust needed on the host)
test-container: linux-image
	$(RUN_LINUX) sh -c 'cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && xvfb-run -a cargo test --workspace'

##@ Containers

## Build the Linux builder image (toolchain, GUI libs, Xvfb)
linux-image:
	$(DOCKER) build --target linux-builder -t $(LINUX_IMAGE) -f $(DOCKERFILE) .

##@ Release builds

## Windows exe and MSI (the other platforms are built in CI)
build: build-windows msi

## Export dist/windows/photox.exe cross-built with mingw-w64
build-windows:
	$(DOCKER) buildx build --target windows-artifact -f $(DOCKERFILE) --output type=local,dest=dist/ .

## dist/linux/photox_*.deb from a release build in the Linux image
deb:
	$(DOCKER) build --target deb-builder -t $(DEB_IMAGE) -f $(DOCKERFILE) .
	$(DOCKER) run --rm --init $(DOCKER_USER) $(DOCKER_MOUNTS) $(DEB_IMAGE) sh -c 'cargo build --release -p px-gui && mkdir -p dist/linux && cargo deb -p px-gui --no-build -o dist/linux/'

## Build the MSI tooling image (msitools)
msi-image:
	$(DOCKER) build --target msi-builder -t $(MSI_IMAGE) -f $(DOCKERFILE) .

## dist/windows/photox.msi from dist/windows/photox.exe (run build-windows first)
msi: msi-image
	$(DOCKER) run --rm $(DOCKER_USER) $(DOCKER_MOUNTS) $(MSI_IMAGE) packaging/windows/build-msi.sh dist/windows/photox.exe $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1) dist/windows/photox.msi

##@ Maintenance

## cargo clean and remove dist/
clean:
	$(CARGO) clean
	rm -rf dist
