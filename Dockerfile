FROM rust:slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY core/ core/
COPY src/ src/
RUN cargo build --locked --release --bin mymedia-organizer
FROM debian:bookworm-slim
COPY LICENSE NOTICE THIRD_PARTY.md /usr/share/doc/mymedia-organizer/
COPY --from=build /src/target/release/mymedia-organizer /usr/local/bin/
USER 65532:65532
EXPOSE 8792
ENTRYPOINT ["mymedia-organizer"]
CMD ["serve", "0.0.0.0:8792"]
