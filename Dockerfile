FROM rust:1-slim-bookworm AS bangun
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev
WORKDIR /app
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
WORKDIR /data
COPY --from=bangun /app/target/release/desa-kata /usr/local/bin/desa-kata
ENV BASIS_DATA=/data/desa.db PORT=8080
VOLUME /data
EXPOSE 8080
CMD ["desa-kata"]
