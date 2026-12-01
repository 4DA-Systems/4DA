// SPDX-License-Identifier: FSL-1.1-Apache-2.0
import { useTranslation } from 'react-i18next';

/**
 * Shown for as long as the Gemini endpoint is selected. Google's Gemini API
 * terms (https://aistudio.google.com/docs/terms, "Unpaid Services") let Google
 * use free-tier prompts and responses to improve its products, with human
 * review; on a billed project it does not.
 */
export function GeminiFreeTierNotice() {
  const { t } = useTranslation();
  return (
    <p
      role="note"
      data-testid="gemini-free-tier-notice"
      className="mt-2 p-2 text-xs text-text-secondary leading-relaxed bg-bg-secondary border border-accent-gold/40 rounded-lg"
    >
      {t('settings.ai.geminiFreeTierNotice')}
    </p>
  );
}
