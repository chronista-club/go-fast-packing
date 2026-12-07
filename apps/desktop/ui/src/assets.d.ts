/** esbuild の text loader で取り込む Phosphor SVG。 */
declare module "*.svg" {
  const svg: string;
  export default svg;
}

interface Window {
  __GFP_APPEARANCE_WINDOW__?: boolean;
  /** macOS の fullsize content view を有効にした native だけが注入する。 */
  __GFP_TITLEBAR__?: boolean;
}
