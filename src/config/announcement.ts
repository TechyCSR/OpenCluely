export interface AnnouncementConfig {
  /** Flip to false to hide the header moving strip completely. */
  enabled: boolean;
  /** Set true to show only on the home page (/), or false for all pages. */
  homeOnly: boolean;
  /** Target URL or section when clicking anywhere on the strip (for example '/#download'). */
  href: string;
  /** Duration in seconds for one marquee pass (higher = slower). */
  speedSeconds: number;
  /** Maximum 2 distinct announcements shown separated across the strip. */
  items: string[];
}

export const ANNOUNCEMENT_CONFIG: AnnouncementConfig = {
  enabled: true,
  homeOnly: false,
  href: '/#download',
  speedSeconds: 24,
  items: [
    'macOS V2 is now live (Apple Silicon & Intel)',
    'Download v2.1.0 for Windows & macOS ->',
  ],
};
