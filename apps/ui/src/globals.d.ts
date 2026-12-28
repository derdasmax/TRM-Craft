interface Window {
  /** Vom Programm vor dem ersten Bild gesetzt: Version, Startanimation und ob eine Grafikkarte zeichnet. `hidden`: Start in den Tray. */
  __TRM_BOOT__?: { version?: string; splash?: 'full' | 'short' | 'off'; sound?: boolean; theme?: 'dark' | 'light' | 'system'; motion?: 'full' | 'reduced' | 'off'; gpu?: boolean; hidden?: boolean; language?: 'de' | 'en' }
}
