# Encrypted PostgreSQL backups for the sync server (see backup.sh).

# age >= 1.3 for hybrid post-quantum recipients (ML-KEM-768 + X25519,
# `age-keygen -pq`); Debian only ships 1.2. `go install` checks the module
# against the Go checksum database (sum.golang.org), so the source is the
# one tagged upstream. GOTOOLCHAIN=local: build with this image's Go and
# never download another toolchain.
FROM golang:1.25.14-trixie AS age
ENV CGO_ENABLED=0 GOTOOLCHAIN=local
RUN go install -trimpath filippo.io/age/cmd/...@v1.3.2

# Same major version as the db service, so pg_dump/pg_restore match it.
FROM postgres:19
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=age /go/bin/age /go/bin/age-keygen /usr/local/bin/
COPY backup.sh /usr/local/bin/backup.sh
RUN chmod 755 /usr/local/bin/backup.sh
ENTRYPOINT ["backup.sh"]
CMD ["loop"]
