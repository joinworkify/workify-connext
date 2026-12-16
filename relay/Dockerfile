FROM rust:1-slim AS build
WORKDIR /src
COPY . .
RUN cargo build --release

FROM debian:stable-slim
COPY --from=build /src/target/release/connext-relay /usr/local/bin/connext-relay
VOLUME /data
EXPOSE 7780
CMD ["connext-relay", "--listen", "0.0.0.0:7780", "--names", "/data/names.txt"]
