FROM node:22-bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends socat ca-certificates git python3 \
    && rm -rf /var/lib/apt/lists/*
RUN npm install -g opencode-ai@1.19.6 && npm cache clean --force
