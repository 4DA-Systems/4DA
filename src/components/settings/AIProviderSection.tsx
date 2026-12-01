// SPDX-License-Identifier: FSL-1.1-Apache-2.0
import { useState, useEffect, useRef, useCallback } from 'react';
import { useTranslation } from 'react-i18next';

import { cmd } from '../../lib/commands';
import { CalibrationSettingsRow } from '../calibration/CalibrationSettingsRow';
import { APIKeyInput } from './APIKeyInput';
import { BriefNarrationStatus } from './BriefNarrationStatus';
import { GeminiFreeTierNotice } from './GeminiFreeTierNotice';
import { ModelEvalSection } from './ModelEvalSection';
import { ReRankingSection } from './ReRankingSection';
import { UsageStatsSection } from './UsageStatsSection';
import { popularEndpoints, getProviderModels, ollamaSynthesisModels, ollamaOtherModels, IDLE_VALIDATION, GEMINI_BASE_URL, isGeminiEndpoint } from './ai-provider-constants';
import type { SettingsForm, AIProviderSectionProps } from './ai-provider-types';
import type { EnvDetection, KeyValidation } from './ai-provider-constants';

export type { SettingsForm, AIProviderSectionProps };

export function AIProviderSection({
  settings,
  settingsForm,
  setSettingsForm,
  ollamaStatus,
  ollamaModels,
  checkOllamaStatus,
  modelRegistry,
  onRefreshRegistry: _onRefreshRegistry,
}: AIProviderSectionProps) {
  const { t } = useTranslation();

  const [envDetection, setEnvDetection] = useState<EnvDetection | null>(null);
  const [importing, setImporting] = useState(false);
  const [validation, setValidation] = useState<KeyValidation>(IDLE_VALIDATION);
  const debounceRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const gemini = settingsForm.provider === 'openai-compatible' && isGeminiEndpoint(settingsForm.baseUrl);

  useEffect(() => {
    cmd('detect_environment').then(setEnvDetection).catch(() => {});
  }, []);

  const validateKey = useCallback((provider: string, key: string, baseUrl?: string) => {
    if (debounceRef.current) clearTimeout(debounceRef.current);
    if (!key.trim() || key === '(imported from environment)') {
      setValidation(IDLE_VALIDATION);
      return;
    }
    debounceRef.current = setTimeout(() => {
      void (async () => {
        setValidation({ status: 'checking', message: t('action.verifying'), models: [] });
        try {
          const result = await cmd('validate_api_key', {
            provider,
            key,
            baseUrl: baseUrl || null,
          });
          if (result.valid) {
            setValidation({
              status: 'valid',
              message: result.model_access.length > 0
                ? t('settings.ai.keyVerifiedModels', { models: result.model_access.join(', ') })
                : t('settings.ai.keyVerified'),
              models: result.model_access,
            });
          } else if (!result.format_ok) {
            setValidation({
              status: 'format_error',
              message: result.error || t('settings.ai.invalidKeyFormat'),
              models: [],
            });
          } else {
            setValidation({
              status: 'invalid',
              message: result.error || t('settings.ai.keyConnectionFailed'),
              models: [],
            });
          }
        } catch {
          setValidation(IDLE_VALIDATION);
        }
      })();
    }, 500);
  }, [t]);

  const handleImportEnv = async (provider: 'anthropic' | 'openai') => {
    setImporting(true);
    try {
      await cmd('import_env_key', { provider });
      setSettingsForm((f) => ({ ...f, provider, apiKey: '(imported from environment)' }));
    } catch { /* user can still enter manually */ }
    finally { setImporting(false); }
  };

  return (
    <>
      <div className="bg-bg-tertiary rounded-lg p-4 border border-border">
        <div className="flex items-center gap-3 mb-3">
          <div className="w-8 h-8 bg-orange-500/20 rounded-lg flex items-center justify-center">
            <span>&#x1f916;</span>
          </div>
          <div>
            <h3 className="text-sm font-medium text-text-primary">{t('settings.ai.title')}</h3>
            <p className="text-xs text-text-muted">{t('settings.ai.description')}</p>
          </div>
        </div>

        <div className="space-y-3">
          {/* Environment key import banner */}
          {envDetection && (envDetection.has_anthropic_env || envDetection.has_openai_env) && (
            <div className="p-3 bg-blue-900/20 border border-blue-500/30 rounded-lg space-y-2">
              <p className="text-xs text-blue-300 font-medium">{t('settings.ai.importFromEnv')}</p>
              {envDetection.has_anthropic_env && (
                <div className="flex items-center justify-between">
                  <span className="text-xs text-text-secondary font-mono">{envDetection.anthropic_env_preview}</span>
                  <button onClick={() => { void handleImportEnv('anthropic'); }} disabled={importing}
                    className="text-xs px-2 py-0.5 bg-blue-500/20 text-blue-300 rounded hover:bg-blue-500/30 transition-colors disabled:opacity-50">
                    {importing ? '...' : t('action.import')}
                  </button>
                </div>
              )}
              {envDetection.has_openai_env && (
                <div className="flex items-center justify-between">
                  <span className="text-xs text-text-secondary font-mono">{envDetection.openai_env_preview}</span>
                  <button onClick={() => { void handleImportEnv('openai'); }} disabled={importing}
                    className="text-xs px-2 py-0.5 bg-blue-500/20 text-blue-300 rounded hover:bg-blue-500/30 transition-colors disabled:opacity-50">
                    {importing ? '...' : t('action.import')}
                  </button>
                </div>
              )}
            </div>
          )}

          <div>
            <label htmlFor="ai-provider-select" className="text-xs text-text-muted block mb-1.5">{t('settings.ai.provider')}</label>
            <select
              id="ai-provider-select"
              value={gemini ? 'gemini' : settingsForm.provider}
              onChange={(e) => {
                // "Gemini" is a preset: the openai-compatible provider with Google's base URL.
                const pickedGemini = e.target.value === 'gemini';
                const newProvider = pickedGemini ? 'openai-compatible' : e.target.value;
                const registryModels = getProviderModels(newProvider, modelRegistry);
                const defaultModel = newProvider === 'openai-compatible' || newProvider === 'none'
                  ? ''
                  : newProvider === 'ollama' && ollamaModels.length > 0
                    ? ollamaModels[0] ?? ''
                    : registryModels[0] ?? '';
                setSettingsForm((f) => ({
                  ...f,
                  provider: newProvider,
                  model: defaultModel,
                  apiKey: '',
                  baseUrl: newProvider === 'ollama'
                    ? 'http://localhost:11434'
                    : pickedGemini ? GEMINI_BASE_URL : '',
                }));
                setValidation(IDLE_VALIDATION);
              }}
              className="w-full px-4 py-2 bg-bg-secondary border border-border rounded-lg text-sm text-text-primary focus:border-orange-500 focus:outline-none"
            >
              <option value="anthropic">{t('settings.ai.providerAnthropic')} ({t('settings.ai.recommended')})</option>
              <option value="openai">{t('settings.ai.providerOpenAI')}</option>
              <option value="gemini">{t('settings.ai.providerGemini')}</option>
              <option value="openai-compatible">{t('settings.ai.providerOpenAICompatible')}</option>
              <option value="ollama">{t('settings.ai.providerOllama')}</option>
              {/* Last: the recommended provider stays first; "none" is a real, selectable choice. */}
              <option value="none">{t('settings.ai.providerNone')}</option>
            </select>
          </div>

          {/* BYOK nudge for local/Ollama users */}
          {settingsForm.provider === 'ollama' && (
            <div className="p-3 bg-green-900/15 border border-green-500/30 rounded-lg">
              <p className="text-xs text-green-400 font-medium mb-1">{t('settings.ai.byokNudgeTitle')}</p>
              <p className="text-xs text-text-muted leading-relaxed">{t('settings.ai.byokNudgeBody')}</p>
              <button
                type="button"
                onClick={() => {
                  const registryModels = getProviderModels('anthropic', modelRegistry);
                  setSettingsForm((f) => ({
                    ...f,
                    provider: 'anthropic',
                    model: registryModels[0] ?? 'claude-sonnet-5',
                    apiKey: '',
                    baseUrl: '',
                  }));
                  setValidation(IDLE_VALIDATION);
                }}
                className="mt-2 text-xs px-3 py-1.5 bg-green-500/20 text-green-300 rounded-lg hover:bg-green-500/30 transition-colors font-medium"
              >
                {t('settings.ai.switchToCloud')}
              </button>
            </div>
          )}

          {/* "Skip — no AI for now" is a real, saved choice: say so, and show
              no key or model for a provider that does not exist. */}
          {settingsForm.provider === 'none' && (
            <p className="text-xs text-text-muted leading-relaxed" data-testid="ai-provider-none-hint">
              {t('settings.ai.providerNoneHint')}
            </p>
          )}

          {settingsForm.provider !== 'ollama' && settingsForm.provider !== 'none' && (
            <APIKeyInput
              settings={settings}
              settingsForm={settingsForm}
              setSettingsForm={setSettingsForm}
              validation={validation}
              validateKey={validateKey}
            />
          )}

          {/* Cloud data disclosure — informed consent, mirrors the onboarding BYOK step */}
          {settingsForm.provider !== 'ollama' && settingsForm.provider !== 'none' && (
            <p className="text-[10px] text-text-muted leading-relaxed border-l-2 border-border/60 pl-2" data-testid="cloud-data-disclosure">
              {t('onboarding.setupAi.cloudDataDisclosure')}
            </p>
          )}

          {settingsForm.provider !== 'openai-compatible' && settingsForm.provider !== 'none' && (
            <div>
              <label htmlFor="ai-model-select" className="text-xs text-text-muted block mb-1.5">{t('settings.ai.model')}</label>
              <select
                id="ai-model-select"
                value={settingsForm.model}
                onChange={(e) => setSettingsForm((f) => ({ ...f, model: e.target.value }))}
                className="w-full px-4 py-2 bg-bg-secondary border border-border rounded-lg text-sm text-text-primary focus:border-orange-500 focus:outline-none"
              >
                {settingsForm.provider === 'ollama' && ollamaModels.length === 0 ? (
                  <>
                    <optgroup label="Synthesis capable">
                      {ollamaSynthesisModels.map((m) => <option key={m} value={m}>{m}</option>)}
                    </optgroup>
                    <optgroup label="Other">
                      {ollamaOtherModels.map((m) => <option key={m} value={m}>{m}</option>)}
                    </optgroup>
                  </>
                ) : (
                  (settingsForm.provider === 'ollama' && ollamaModels.length > 0
                    ? ollamaModels
                    : getProviderModels(settingsForm.provider, modelRegistry)
                  ).map((m) => {
                    const name = typeof m === 'string' ? m : (m as Record<string, string>)?.name ?? '';
                    return name ? <option key={name} value={name}>{name}</option> : null;
                  })
                )}
              </select>
              {settingsForm.provider === 'ollama' && (
                <div className="flex items-center gap-2 mt-2">
                  <p className="text-xs text-text-muted">
                    {/* eslint-disable i18next/no-literal-string */}
                    {ollamaStatus?.running
                      ? <span className="text-green-400">&#x2713; {t('settings.ai.ollamaRunning', { version: ollamaStatus.version, count: ollamaModels.length })}</span>
                      : <span className="text-yellow-400">&#x25cb; {t('settings.ai.ollamaNotDetected')}</span>}
                    {/* eslint-enable i18next/no-literal-string */}
                  </p>
                  <button
                    onClick={() => checkOllamaStatus(settingsForm.baseUrl || undefined)}
                    className="text-[10px] px-2 py-0.5 text-text-muted hover:text-orange-400 bg-bg-tertiary rounded transition-colors"
                  >
                    {t('settings.ai.recheck')}
                  </button>
                </div>
              )}
            </div>
          )}

          {settingsForm.provider === 'openai-compatible' && (
            <div>
              <label htmlFor="ai-model-name" className="text-xs text-text-muted block mb-1.5">{t('settings.ai.modelName')}</label>
              <input
                id="ai-model-name"
                type="text"
                value={settingsForm.model}
                onChange={(e) => setSettingsForm((f) => ({ ...f, model: e.target.value }))}
                placeholder={t('settings.ai.modelNamePlaceholder')}
                className="w-full px-4 py-2 bg-bg-secondary border border-border rounded-lg text-sm text-text-primary placeholder:text-text-muted focus:border-orange-500 focus:outline-none font-mono"
              />
            </div>
          )}

          {settingsForm.provider === 'ollama' && (
            <div>
              <label htmlFor="ai-base-url" className="text-xs text-text-muted block mb-1.5">{t('settings.ai.baseUrl')}</label>
              <input
                id="ai-base-url"
                type="text"
                value={settingsForm.baseUrl}
                onChange={(e) => setSettingsForm((f) => ({ ...f, baseUrl: e.target.value }))}
                placeholder="http://localhost:11434"
                className="w-full px-4 py-2 bg-bg-secondary border border-border rounded-lg text-sm text-text-primary placeholder:text-text-muted focus:border-orange-500 focus:outline-none font-mono"
              />
            </div>
          )}

          {settingsForm.provider === 'openai-compatible' && (
            <div>
              <label htmlFor="ai-base-url" className="text-xs text-text-muted block mb-1.5">{t('settings.ai.baseUrl')}</label>
              <input
                id="ai-base-url"
                type="text"
                value={settingsForm.baseUrl}
                onChange={(e) => setSettingsForm((f) => ({ ...f, baseUrl: e.target.value }))}
                placeholder="https://api.groq.com/openai/v1"
                className="w-full px-4 py-2 bg-bg-secondary border border-border rounded-lg text-sm text-text-primary placeholder:text-text-muted focus:border-orange-500 focus:outline-none font-mono"
              />
              <div className="mt-2">
                <p className="text-[10px] text-text-muted mb-1.5">{t('settings.ai.popularEndpoints')}</p>
                <div className="flex flex-wrap gap-1.5">
                  {popularEndpoints.map((ep) => (
                    <button
                      key={ep.name}
                      type="button"
                      onClick={() => setSettingsForm((f) => ({ ...f, baseUrl: ep.url }))}
                      className="text-[10px] px-2 py-0.5 text-text-secondary hover:text-orange-400 bg-bg-secondary border border-border rounded hover:border-orange-500/30 transition-colors"
                    >
                      {ep.name}
                    </button>
                  ))}
                </div>
              </div>
              {gemini && <GeminiFreeTierNotice />}
            </div>
          )}

          <BriefNarrationStatus settings={settings} />

          <CalibrationSettingsRow />
        </div>
      </div>

      {(settingsForm.provider === 'ollama' || settingsForm.provider === 'openai-compatible') && (
        <ModelEvalSection />
      )}

      <ReRankingSection settingsForm={settingsForm} setSettingsForm={setSettingsForm} />

      {settings && (
        <UsageStatsSection settings={settings} provider={settingsForm.provider} />
      )}
    </>
  );
}
