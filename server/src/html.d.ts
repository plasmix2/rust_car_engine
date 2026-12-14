// wrangler bundles .html files as text modules
declare module "*.html" {
  const text: string;
  export default text;
}

// and pictures as bytes
declare module "*.jpg" {
  const bytes: ArrayBuffer;
  export default bytes;
}
