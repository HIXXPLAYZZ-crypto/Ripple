/**
 * Structured Pino logger with automatic secret redaction.
 */

import pino from 'pino';

export function createLogger(level = 'info', pretty = false) {
  return pino({
    level,
    base: { service: 'ripple' },
    timestamp: pino.stdTimeFunctions.isoTime,
    redact: {
      paths: [
        'token',
        'password',
        'secret',
        'authorization',
        'cookie',
        'req.headers.authorization',
        'req.headers.cookie',
        '*.token',
        '*.password',
        '*.secret',
        '*.clientSecret',
        '*.databaseUrl',
        '*.redisUrl',
      ],
      censor: '[REDACTED]',
    },
    ...(pretty ? {} : {}),
  });
}
