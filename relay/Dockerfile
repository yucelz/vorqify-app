# docker build -t vorqify-relay relay
FROM rust:1.91-slim-bookworm AS build
RUN cargo install --locked --root /out --features server --version 1.7.0 iroh-relay

FROM debian:bookworm-slim
# To check who is on the other side of an https address.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=build /out/bin/iroh-relay /usr/local/bin/
# Certificates are kept here. The relay needs no administrator rights.
RUN install -d -o nobody /var/lib/relay
USER nobody
VOLUME /var/lib/relay
EXPOSE 80 443 7842/udp
CMD ["iroh-relay", "--config-path", "/etc/relay.toml"]
