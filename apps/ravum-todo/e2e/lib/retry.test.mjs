import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isRetryableFailure } from './retry.mjs';

const url = 'http://127.0.0.1:5000/api/tasks';
const refused = { url, errorText: 'net::ERR_NO_BUFFER_SPACE', canceled: false, responseStatus: null };
const page = (extra = {}) => ({
  exceptions: [],
  consoleErrors: [],
  httpErrors: [],
  logErrors: [{ text: 'Failed to load resource: net::ERR_NO_BUFFER_SPACE', url }],
  networkFailures: [refused],
  ...extra,
});
const badRequest = {
  httpErrors: [{ status: 400, url }],
  logErrors: [{ text: 'Failed to load resource: the server responded with a status of 400 (Bad Request)' }],
};

test('retries the refused local request, also beside an expected HTTP error', () => {
  assert.equal(isRetryableFailure([page()]), true);
  assert.equal(isRetryableFailure([page(badRequest)], [400]), true);
});

test('does not retry anything else', () => {
  const refusals = [
    [],
    [page({ networkFailures: [], logErrors: [] })],
    [page({ networkFailures: [{ ...refused, errorText: 'net::ERR_CONNECTION_REFUSED' }] })],
    [page({ networkFailures: [{ ...refused, url: 'http://example.com/' }] })],
    [page({ networkFailures: [refused, { ...refused, errorText: 'net::ERR_FAILED' }] })],
    [page({ exceptions: [{ text: 'TypeError' }] })],
    [page({ consoleErrors: [{ text: 'boom' }] })],
    [page({ logErrors: [{ text: 'boom' }] })],
    [page(badRequest)],
    [page(), page({ httpErrors: [{ status: 500, url }] })],
  ];
  for (const pages of refusals) assert.equal(isRetryableFailure(pages), false, JSON.stringify(pages));
});
