// One retry, for one environment fault seen on Windows CI runners: the browser
// refusing a local request with net::ERR_NO_BUFFER_SPACE. Anything else recorded
// beside it keeps the failure as it is.

export const RETRYABLE_ERROR = 'net::ERR_NO_BUFFER_SPACE';

const LOCAL_URL = /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?\//;

/**
 * True when the only unexpected thing the scenario's tabs recorded is that fault.
 * `expectedStatuses` are the HTTP errors the scenario provokes on purpose.
 */
export function isRetryableFailure(pages, expectedStatuses = []) {
  let refused = 0;
  for (const page of pages ?? []) {
    if (page.exceptions.length || page.consoleErrors.length) return false;
    for (const failure of page.networkFailures) {
      if (failure.canceled && failure.responseStatus != null) continue;
      if (failure.errorText !== RETRYABLE_ERROR || !LOCAL_URL.test(failure.url)) return false;
      refused += 1;
    }
    if (page.httpErrors.some((error) => !expectedStatuses.includes(error.status))) return false;
    const unexplained = page.logErrors.some((entry) => {
      const text = entry.text ?? '';
      if (text.endsWith(RETRYABLE_ERROR)) return false;
      return !expectedStatuses.some((status) => text.includes(`status of ${status} `));
    });
    if (unexplained) return false;
  }
  return refused > 0;
}
