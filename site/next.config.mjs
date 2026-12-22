import { fileURLToPath } from 'node:url';
import { createMDX } from 'fumadocs-mdx/next';

const withMDX = createMDX();

/** @type {import('next').NextConfig} */
const config = {
  output: 'export',
  // docs/guide/index.html rather than docs/guide.html, so any static host serves /docs/guide.
  trailingSlash: true,
  images: {
    unoptimized: true,
  },
  reactStrictMode: true,
  // The remote protocol page includes docs/protocol, which is outside this folder.
  turbopack: { root: fileURLToPath(new URL('..', import.meta.url)) },
};

export default withMDX(config);
