import { parseMessage } from '../messages';
import { resumeNotice, restoredPointIds, shouldRecordPoint } from '../resume';
import type { SurveyResume } from '../types';

const TOKEN = '2sF9qZ7mK4pR8vT1xW6yB3nJ5hL0cD9aE2gU4iS7oQ';

const resume: SurveyResume = {
  surveyId: 'srv_1a2b3c_4',
  pointIndex: 3,
  pointCount: 9,
  capturedPointIds: ['pt_001', 'pt_002'],
  active: true,
};

function authOk(extra: Record<string, unknown> = {}) {
  return JSON.stringify({
    protocol: 'neutrafi.remote',
    version: 1,
    id: 's-1',
    type: 'auth_ok',
    payload: {
      sessionToken: TOKEN,
      expiresInSec: 600,
      desktop: { name: 'Studio Mac', appVersion: '2.4.0' },
      capabilities: ['control', 'survey_mic'],
      ...extra,
    },
  });
}

describe('resume hint in auth_ok', () => {
  test('older desktops without a hint still parse', () => {
    const message = parseMessage(authOk());
    expect(message.type).toBe('auth_ok');
    if (message.type !== 'auth_ok') throw new Error('expected auth_ok');
    expect(message.payload.resume).toBeUndefined();
  });

  test('the hint is carried through the parser', () => {
    const message = parseMessage(authOk({ resume }));
    if (message.type !== 'auth_ok') throw new Error('expected auth_ok');
    expect(message.payload.resume).toEqual(resume);
  });

  test('positions outside the survey are rejected', () => {
    expect(() => parseMessage(authOk({ resume: { ...resume, pointIndex: 10 } }))).toThrow();
    expect(() => parseMessage(authOk({ resume: { ...resume, pointIndex: 0 } }))).toThrow();
    expect(() => parseMessage(authOk({ resume: { ...resume, pointCount: 0 } }))).toThrow();
  });

  test('a malformed captured list is rejected', () => {
    expect(() =>
      parseMessage(authOk({ resume: { ...resume, capturedPointIds: 'pt_001' } })),
    ).toThrow();
  });
});

describe('restored positions', () => {
  test('restored points are never recorded again', () => {
    expect([...restoredPointIds(resume)]).toEqual(['pt_001', 'pt_002']);
    expect(shouldRecordPoint(resume, 'pt_001')).toBe(false);
    expect(shouldRecordPoint(resume, 'pt_002')).toBe(false);
    expect(shouldRecordPoint(resume, 'pt_003')).toBe(true);
  });

  test('without a hint every point may be recorded', () => {
    expect(shouldRecordPoint(null, 'pt_001')).toBe(true);
    expect(shouldRecordPoint(undefined, 'pt_001')).toBe(true);
  });
});

describe('resume notice', () => {
  test('names the position the phone continues at', () => {
    expect(resumeNotice(resume)).toBe('Continuing at position 3 of 9');
  });

  test('says the desktop must resume first when the survey is not live yet', () => {
    expect(resumeNotice({ ...resume, active: false })).toBe(
      'Continuing at position 3 of 9. Waiting for the desktop to resume this survey.',
    );
  });

  test('is absent without a saved survey', () => {
    expect(resumeNotice(null)).toBeNull();
  });
});
