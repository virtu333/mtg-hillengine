# Workspace image for Railway (or any Docker host).
# Data lives in DATA_DIR, which should be a mounted volume.
FROM node:22-bookworm-slim

WORKDIR /app
ENV NODE_ENV=production DATA_DIR=/data PORT=8787

COPY package.json package-lock.json ./
# Dev dependencies are kept: the server runs TypeScript through tsx, and card sync uses it too.
RUN npm ci --include=dev && npm cache clean --force

COPY . .
RUN npm run build

EXPOSE 8787
CMD ["sh", "scripts/start.sh"]
