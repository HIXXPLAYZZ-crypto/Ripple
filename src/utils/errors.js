/**
 * Typed domain errors with HTTP status codes and safe public messages.
 */

export class RippleError extends Error {
  constructor(code, message, httpStatus = 500, extra = {}) {
    super(message);
    this.name = 'RippleError';
    this.code = code;
    this.httpStatus = httpStatus;
    Object.assign(this, extra);
  }

  publicMessage() {
    if (
      this.code === 'DATABASE_ERROR' ||
      this.code === 'CACHE_ERROR' ||
      this.code === 'INTERNAL_ERROR' ||
      this.code === 'CONFIG_ERROR'
    ) {
      return 'An internal service error occurred. Please try again later.';
    }
    if (this.code === 'SECURITY_ERROR') {
      return 'Request blocked by security policy.';
    }
    return this.message;
  }

  static config(msg) { return new RippleError('CONFIG_ERROR', msg, 500); }
  static validation(msg) { return new RippleError('VALIDATION_ERROR', msg, 400); }
  static unauthorized(msg) { return new RippleError('UNAUTHORIZED', msg, 401); }
  static forbidden(msg) { return new RippleError('FORBIDDEN', msg, 403); }
  static notFound(msg) { return new RippleError('NOT_FOUND', msg, 404); }
  static conflict(msg) { return new RippleError('CONFLICT', msg, 409); }
  static rateLimited(retryAfterSecs) {
    return new RippleError(
      'RATE_LIMITED',
      `Rate limited. Retry after ${retryAfterSecs}s`,
      429,
      { retryAfterSecs },
    );
  }
  static serviceUnavailable(msg) { return new RippleError('SERVICE_UNAVAILABLE', msg, 503); }
  static database(msg) { return new RippleError('DATABASE_ERROR', msg, 500); }
  static audio(msg) { return new RippleError('AUDIO_ERROR', msg, 500); }
  static security(msg) { return new RippleError('SECURITY_ERROR', msg, 403); }
  static timeout(msg) { return new RippleError('TIMEOUT', msg, 504); }
  static maintenance() {
    return new RippleError('MAINTENANCE', 'Maintenance mode is currently active', 503);
  }
  static premiumRequired({ featureId, featureName, requiredPlan, currentPlan }) {
    return new RippleError(
      'PREMIUM_REQUIRED',
      `Premium feature '${featureName}' requires the ${requiredPlan} plan (current: ${currentPlan})`,
      403,
      { featureId, featureName, requiredPlan, currentPlan },
    );
  }
}
