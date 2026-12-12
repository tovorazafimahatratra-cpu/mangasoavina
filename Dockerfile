# Image de production : binaire Rust statique (musl) dans une image minimale.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY templates ./templates
COPY locales ./locales
COPY static ./static
RUN cargo build --release --locked

FROM alpine:3
RUN apk add --no-cache ca-certificates tzdata && adduser -D -H -u 10001 app
COPY --from=build /src/target/release/mangasoavina /usr/local/bin/mangasoavina
USER app
ENV ADRESSE_ECOUTE=0.0.0.0:8080 LOG_JSON=1
EXPOSE 8080
ENTRYPOINT ["mangasoavina"]
CMD ["serve"]
