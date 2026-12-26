package yike

import "errors"

// ErrLoginRequired means the account pool has no usable account.
var ErrLoginRequired = errors.New("账号池为空或全部失效，请先在控制台扫码登录希沃账号")

// UpstreamError is a streamed upstream error payload.
type UpstreamError struct {
	Message string
	Code    string
}

func (e *UpstreamError) Error() string { return e.Message }

// HTTPError describes a non-2xx upstream response.
type HTTPError struct {
	Status  int
	Message string
	Body    string
}

func (e *HTTPError) Error() string { return e.Message }
