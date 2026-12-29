FROM rust:1.100.1-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS build
WORKDIR /build
RUN apk add --no-cache build-base ca-certificates
ENV CARGO_PROFILE_RELEASE_STRIP=symbols \
    CARGO_PROFILE_RELEASE_LTO=thin \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
    CARGO_PROFILE_RELEASE_OPT_LEVEL=s
COPY Cargo.toml Cargo.lock build.rs ./
COPY migrations ./migrations
COPY src ./src
COPY examples ./examples
COPY tests ./tests
COPY golden ./golden
RUN cargo build --locked --release --no-default-features --features postgres

FROM alpine:3.24@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf AS runtime
ARG VERSION=1.0.1
ARG VCS_REF=unknown
ARG SOURCE=https://github.com/rafaelvitoadrian/akunkeuangan-service-rust
LABEL org.opencontainers.image.title="akunkeuangan-service-rust" \
    org.opencontainers.image.version="$VERSION" \
    org.opencontainers.image.revision="$VCS_REF" \
    org.opencontainers.image.source="$SOURCE" \
    org.opencontainers.image.licenses="MIT"
RUN apk upgrade --no-cache && apk add --no-cache ca-certificates curl
ENV REPO_BACKEND=postgres \
    DATABASE_URL= \
    POSTGRES_AUTO_MIGRATE=true \
    POSTGRES_BOOTSTRAP_USER= \
    PORT=9091 \
    SERVER_PORT=9091 \
    APP_UTC_OFFSET_MINUTES=420 \
    RUST_LOG=info \
    APP_LOG_FILE=
# DATABASE_PASSWORD is intentionally supplied as a runtime Railway Variable.
COPY --from=build /build/target/release/akunkeuangan_service /usr/local/bin/akunkeuangan_service
COPY LICENSE THIRD-PARTY-NOTICES.md /usr/share/doc/akunkeuangan-service-rust/
WORKDIR /app
RUN mkdir /app/uploads && chown 65532:65532 /app/uploads && chmod 0700 /app/uploads
ENV FILETRANSFER_TARGET_DIRECTORY=/app/uploads
USER 65532:65532
EXPOSE 9091
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD curl --fail --silent --output /dev/null --max-time 4 "http://127.0.0.1:${PORT:-${SERVER_PORT:-9091}}/health/ready" || exit 1
ENTRYPOINT ["/usr/local/bin/akunkeuangan_service"]
