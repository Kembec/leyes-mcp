# The program and its data, nothing else. `scripts/publish-image.sh` builds the same image without Docker.
# Build this one from a directory that holds `leyes-mcp` (linux/amd64) and `leyes.data`:
# docker build -f edge/Dockerfile --platform linux/amd64 DIRECTORY
FROM gcr.io/distroless/cc-debian12:nonroot
COPY leyes-mcp leyes.data /
EXPOSE 8080
ENTRYPOINT ["/leyes-mcp", "--data", "/leyes.data", "--http", "0.0.0.0:8080", "--trust-proxy", "--per-minute", "120", "--burst", "40"]
