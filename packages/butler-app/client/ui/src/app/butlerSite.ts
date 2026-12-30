import type { AppLocale } from "./copy.ts";

/** Butler's website; the privacy policy lives there. */
const BUTLER_SITE_URL = "https://butler-agent.com";
/** The guide site's icon, shipped in the app so first run needs no network fetch for it. */
export const BUTLER_SITE_ICON = "/site-icons/butler-agent.com.svg";

/** The privacy policy in the app's language: Korean at /privacy/, other languages at /en/privacy/. */
export function privacyPolicyUrl(locale: AppLocale): string {
  return locale === "ko-KR" ? `${BUTLER_SITE_URL}/privacy/` : `${BUTLER_SITE_URL}/en/privacy/`;
}
