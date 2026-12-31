'use strict';

// What one answer from the Claude API means for the key that got it: 'ok', 'used-up', 'refused'
// or 'keep'. What each means is in providers.js, which has the same for the other services.
const { anthropic } = require('./providers');

module.exports = { classifyResponse: (status, body) => anthropic.classify(status, body) };
