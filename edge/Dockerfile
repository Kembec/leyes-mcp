# The program and its data, nothing else. Build it from a directory that holds `leyes-mcp` (linux/amd64) and
# `leyes.data`, for instance in CI: docker build -f edge/Dockerfile --platform linux/amd64 DIRECTORY
FROM gcr.io/distroless/cc-debian12:nonroot
COPY leyes-mcp leyes.data /
EXPOSE 8080
ENTRYPOINT ["/leyes-mcp", "--data", "/leyes.data", "--http", "0.0.0.0:8080", "--trust-proxy", "--per-minute", "120", "--burst", "40"]
