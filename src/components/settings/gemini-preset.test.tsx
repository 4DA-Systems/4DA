// SPDX-License-Identifier: FSL-1.1-Apache-2.0
import { useState } from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';

import { AIProviderSection } from './AIProviderSection';
import { GEMINI_BASE_URL, isGeminiEndpoint, popularEndpoints } from './ai-provider-constants';
import type { SettingsForm } from './ai-provider-types';

vi.mock('../../lib/commands', () => ({ cmd: () => Promise.resolve(null) }));
vi.mock('./APIKeyInput', () => ({ APIKeyInput: () => <div data-testid="api-key-input" /> }));
vi.mock('./BriefNarrationStatus', () => ({ BriefNarrationStatus: () => null }));
vi.mock('./ModelEvalSection', () => ({ ModelEvalSection: () => null }));
vi.mock('./UsageStatsSection', () => ({ UsageStatsSection: () => null }));
vi.mock('./ReRankingSection', () => ({ ReRankingSection: () => null }));
vi.mock('../calibration/CalibrationSettingsRow', () => ({ CalibrationSettingsRow: () => null }));

const baseForm: SettingsForm = {
  provider: 'anthropic',
  apiKey: '',
  model: 'claude-sonnet-5',
  baseUrl: '',
  rerankEnabled: true,
  maxItems: 15,
  minScore: 0.25,
  dailyTokenLimit: 100000,
  dailyCostLimit: 50,
};

let latest: SettingsForm = baseForm;

function Harness({ initial }: { initial: SettingsForm }) {
  const [form, setForm] = useState(initial);
  latest = form;
  return (
    <AIProviderSection
      settings={null}
      settingsForm={form}
      setSettingsForm={setForm}
      ollamaStatus={null}
      ollamaModels={[]}
      checkOllamaStatus={vi.fn()}
      modelRegistry={null}
      onRefreshRegistry={vi.fn()}
    />
  );
}

beforeEach(() => {
  latest = baseForm;
});

describe('isGeminiEndpoint', () => {
  it('matches Google\'s Gemini host only', () => {
    expect(isGeminiEndpoint(GEMINI_BASE_URL)).toBe(true);
    expect(isGeminiEndpoint('https://generativelanguage.googleapis.com/v1beta/openai/')).toBe(true);
    expect(isGeminiEndpoint('https://GENERATIVELANGUAGE.googleapis.com/v1beta/openai')).toBe(true);
    expect(isGeminiEndpoint('https://api.groq.com/openai/v1')).toBe(false);
    expect(isGeminiEndpoint('https://generativelanguage.googleapis.com.evil.example/v1')).toBe(false);
    expect(isGeminiEndpoint('')).toBe(false);
    expect(isGeminiEndpoint(undefined)).toBe(false);
    expect(isGeminiEndpoint('not a url')).toBe(false);
  });

  it('is offered as a popular endpoint', () => {
    expect(popularEndpoints.find((e) => e.name === 'Gemini')?.url).toBe(GEMINI_BASE_URL);
  });
});

describe('Gemini preset', () => {
  it('picking Gemini fills the base URL on the openai-compatible provider and leaves model and key for the user', () => {
    render(<Harness initial={baseForm} />);
    expect(screen.queryByTestId('gemini-free-tier-notice')).toBeNull();

    fireEvent.change(screen.getByLabelText('settings.ai.provider'), { target: { value: 'gemini' } });

    expect(latest.provider).toBe('openai-compatible');
    expect(latest.baseUrl).toBe(GEMINI_BASE_URL);
    expect(latest.model).toBe('');
    expect(latest.apiKey).toBe('');
    expect(screen.getByLabelText('settings.ai.provider')).toHaveValue('gemini');
    expect(screen.getByTestId('api-key-input')).toBeInTheDocument();
    expect(screen.getByTestId('gemini-free-tier-notice')).toHaveTextContent('settings.ai.geminiFreeTierNotice');
  });

  it('shows the free-tier notice for a saved Gemini endpoint and hides it for other endpoints', () => {
    const { unmount } = render(
      <Harness initial={{ ...baseForm, provider: 'openai-compatible', model: '', baseUrl: GEMINI_BASE_URL }} />,
    );
    expect(screen.getByTestId('gemini-free-tier-notice')).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('settings.ai.baseUrl'), { target: { value: 'https://api.groq.com/openai/v1' } });
    expect(screen.queryByTestId('gemini-free-tier-notice')).toBeNull();
    expect(screen.getByLabelText('settings.ai.provider')).toHaveValue('openai-compatible');
    unmount();

    render(<Harness initial={{ ...baseForm, provider: 'openai-compatible', model: '', baseUrl: '' }} />);
    fireEvent.click(screen.getByRole('button', { name: 'Gemini' }));
    expect(latest.baseUrl).toBe(GEMINI_BASE_URL);
    expect(screen.getByTestId('gemini-free-tier-notice')).toBeInTheDocument();
  });
});
