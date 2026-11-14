FROM golang:1.23-alpine AS b
RUN apk add --no-cache build-base
WORKDIR /src
COPY . .
RUN CGO_ENABLED=1 go build -o /app .
FROM alpine:3.20
COPY --from=b /app /app
CMD ["/app"]
