const assert = require('node:assert/strict');
const { test } = require('node:test');
const Upload = require('../control-plane/server/static/admin/asset-upload.js');
const jpeg = { name: 'screenshot.jpg', type: 'image/jpeg', size: 100 };

test('suggested destinations use file format and selected metadata field', () => {
  assert.equal(Upload.suggestedPath('aliens', 'screenshot_path', jpeg), 'media/aliens/screenshot.jpg');
  assert.equal(Upload.suggestedPath('kinst', 'logo_path', { name: 'logo.png', type: '', size: 100 }), 'media/kinst/logo.png');
  assert.throws(() => Upload.suggestedPath('../bad', 'logo_path', jpeg));
  assert.throws(() => Upload.suggestedPath('aliens', 'not_a_field', jpeg));
});
test('JPEG cannot be mislabeled SVG or PNG; JPEG aliases are accepted', () => {
  for (const path of ['media/aliens/screenshot.svg', 'media/aliens/screenshot.png']) {
    assert.throws(() => Upload.validateUpload(path, jpeg), /Changing a filename does not convert/);
  }
  Upload.validateUpload('media/aliens/screenshot.JPEG', jpeg);
  Upload.validateUpload('media/aliens/screenshot.jpg', { ...jpeg, type: '' });
});
test('safe paths use the shipped protected API, correctly encoding spaces', () => {
  assert.equal(Upload.assetUrl('media/kinst/7873-1 (1).jpg'), '/api/v1/assets/media/kinst/7873-1%20(1).jpg');
  for (const path of ['', '/image.jpg', 'media/../image.jpg', 'https://elsewhere/image.jpg', 'a\\b', 'a//b']) {
    assert.throws(() => Upload.assetUrl(path));
  }
});
test('size and unsupported image errors are actionable; generic media remains supported', () => {
  assert.throws(() => Upload.validateUpload('a.jpg', { ...jpeg, size: 0 }), /nonempty/);
  assert.throws(() => Upload.validateUpload('a.jpg', { ...jpeg, size: 10 * 1024 * 1024 + 1 }), /10 MiB/);
  assert.throws(() => Upload.validateUpload('a.bmp', { name: 'a.bmp', type: 'image/bmp', size: 10 }), /JPEG, PNG/);
  Upload.validateUpload('a.jpg', { ...jpeg, size: 10 * 1024 * 1024 });
  Upload.validateUpload('a.webm', { name: 'a.webm', type: 'video/webm', size: 10 });
});

// The upload flow itself (existence check, confirmation, PUT) is tested with the image
// board that runs it: tools/test-admin-image-board.cjs.
