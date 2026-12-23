// Password + authenticator-app (TOTP, RFC 6238) lock for DPLocker.
// Works with any standard authenticator: Authenticator extension, Google/Microsoft Authenticator.
package main

import (
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha1"
	"encoding/base32"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/skip2/go-qrcode"
	"golang.org/x/crypto/bcrypt"
)

const (
	authFileName       = "auth.json"
	totpIssuer         = "DPLocker"
	totpPeriodSeconds  = 30
	totpAllowedDrift   = 1
	minPasswordLength  = 6
	maxFailedAttempts  = 5
	baseLockoutSeconds = 30
)

type authData struct {
	PasswordHash string `json:"passwordHash"`
	TotpSecret   string `json:"totpSecret"`
	AccountName  string `json:"accountName"`
	KdfSalt      string `json:"kdfSalt"`
	WrappedKey   string `json:"wrappedKey"`
}

// Ensures the account has a wrapped master key, creating one for lockers set up by an
// older unencrypted build, then returns the unwrapped key. Caller holds authMutex.
func ensureMasterKey(data *authData, password string) ([]byte, error) {
	if data.KdfSalt == "" || data.WrappedKey == "" {
		salt := randomBytes(16)
		key := randomBytes(keyLength)
		wrapped, err := wrapKey(password, salt, key)
		if err != nil {
			return nil, err
		}
		data.KdfSalt = hex.EncodeToString(salt)
		data.WrappedKey = wrapped
		if err := saveAuth(data); err != nil {
			return nil, err
		}
		return key, nil
	}
	salt, err := hex.DecodeString(data.KdfSalt)
	if err != nil {
		return nil, err
	}
	return unwrapKey(password, salt, data.WrappedKey)
}

var (
	authMutex       sync.Mutex
	pendingSecret   string
	lastUsedStep    int64
	failedAttempts  int
	lockedUntil     time.Time
	base32NoPadding = base32.StdEncoding.WithPadding(base32.NoPadding)
)

func authPath() string {
	return filepath.Join(rootDirectory, authFileName)
}

func loadAuth() (*authData, bool) {
	bytes, err := os.ReadFile(authPath())
	if err != nil {
		return nil, false
	}
	var data authData
	if json.Unmarshal(bytes, &data) != nil || data.PasswordHash == "" || data.TotpSecret == "" {
		return nil, false
	}
	return &data, true
}

func saveAuth(data *authData) error {
	bytes, err := json.MarshalIndent(data, "", "  ")
	if err != nil {
		return err
	}
	// Write then rename so a pulled USB mid-save can't leave a half-written auth file.
	temporary := authPath() + ".tmp"
	if err := os.WriteFile(temporary, bytes, 0o600); err != nil {
		return err
	}
	return os.Rename(temporary, authPath())
}

func newSecret() string {
	bytes := make([]byte, 20)
	rand.Read(bytes)
	return base32NoPadding.EncodeToString(bytes)
}

func totpCode(secret string, step int64) string {
	key, err := base32NoPadding.DecodeString(strings.ToUpper(secret))
	if err != nil {
		return ""
	}
	message := make([]byte, 8)
	binary.BigEndian.PutUint64(message, uint64(step))
	mac := hmac.New(sha1.New, key)
	mac.Write(message)
	sum := mac.Sum(nil)
	offset := sum[len(sum)-1] & 0x0f
	value := binary.BigEndian.Uint32(sum[offset:offset+4]) & 0x7fffffff
	return fmt.Sprintf("%06d", value%1000000)
}

// Returns the matched time step so a code can't be replayed within its window.
func verifyTotp(secret, code string) (int64, bool) {
	code = strings.ReplaceAll(strings.TrimSpace(code), " ", "")
	if len(code) != 6 {
		return 0, false
	}
	current := time.Now().Unix() / totpPeriodSeconds
	for drift := int64(-totpAllowedDrift); drift <= totpAllowedDrift; drift++ {
		step := current + drift
		if hmac.Equal([]byte(totpCode(secret, step)), []byte(code)) {
			return step, true
		}
	}
	return 0, false
}

func otpauthURI(secret, account string) string {
	label := url.PathEscape(totpIssuer + ":" + account)
	return fmt.Sprintf("otpauth://totp/%s?secret=%s&issuer=%s&algorithm=SHA1&digits=6&period=%d",
		label, secret, url.QueryEscape(totpIssuer), totpPeriodSeconds)
}

// Must be called with authMutex held. Lockout doubles each time it triggers.
func checkLockout() (bool, string) {
	if time.Now().Before(lockedUntil) {
		seconds := int(time.Until(lockedUntil).Seconds()) + 1
		return true, fmt.Sprintf("Too many attempts. Try again in %d seconds.", seconds)
	}
	return false, ""
}

func registerFailure() {
	failedAttempts++
	if failedAttempts%maxFailedAttempts == 0 {
		multiplier := 1 << (failedAttempts/maxFailedAttempts - 1)
		lockedUntil = time.Now().Add(time.Duration(baseLockoutSeconds*multiplier) * time.Second)
	}
}

// Checks password + code against stored auth. Must be called with authMutex held.
func verifyCredentials(data *authData, password, code string) (bool, string) {
	if locked, message := checkLockout(); locked {
		return false, message
	}
	passwordOk := bcrypt.CompareHashAndPassword([]byte(data.PasswordHash), []byte(password)) == nil
	step, codeOk := verifyTotp(data.TotpSecret, code)
	if !passwordOk || !codeOk || step <= lastUsedStep {
		registerFailure()
		if passwordOk && codeOk {
			return false, "That code was already used. Wait for the next one."
		}
		return false, "Wrong password or code."
	}
	lastUsedStep = step
	failedAttempts = 0
	return true, ""
}

func qrPNG(content string) []byte {
	png, err := qrcode.Encode(content, qrcode.Medium, 280)
	if err != nil {
		return nil
	}
	return png
}

func isConfigured() bool {
	_, configured := loadAuth()
	return configured
}

// Starts linking an authenticator: makes a new secret and the QR code that carries it.
// Nothing is saved until finishSetup or finishRelink gets a matching code.
func beginLink(accountName string) (secret string, qr []byte) {
	authMutex.Lock()
	defer authMutex.Unlock()
	account := strings.TrimSpace(accountName)
	if account == "" {
		account = "USB Drive"
	}
	pendingSecret = newSecret()
	return pendingSecret, qrPNG(otpauthURI(pendingSecret, account))
}

// First run: stores the password and authenticator, then opens the new locker.
func finishSetup(password, code, accountName string) error {
	authMutex.Lock()
	defer authMutex.Unlock()
	if _, configured := loadAuth(); configured {
		return errors.New("This drive already has a locker.")
	}
	if len(password) < minPasswordLength {
		return fmt.Errorf("Password needs at least %d characters.", minPasswordLength)
	}
	step, ok := verifyTotp(pendingSecret, code)
	if pendingSecret == "" || !ok {
		return errors.New("That code doesn’t match. Check the authenticator and try again.")
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(password), bcrypt.DefaultCost)
	if err != nil {
		return errors.New("Could not secure password.")
	}
	data := &authData{PasswordHash: string(hash), TotpSecret: pendingSecret, AccountName: accountName}
	if err := saveAuth(data); err != nil {
		return errors.New("Could not save settings: " + err.Error())
	}
	key, err := ensureMasterKey(data, password)
	if err != nil {
		return errors.New("Could not set up encryption.")
	}
	if err := unlockVault(key); err != nil {
		return errors.New("Could not open the locker: " + err.Error())
	}
	pendingSecret = ""
	lastUsedStep = step
	return nil
}

func login(password, code string) error {
	authMutex.Lock()
	defer authMutex.Unlock()
	data, configured := loadAuth()
	if !configured {
		return errors.New("Not set up yet.")
	}
	if ok, message := verifyCredentials(data, password, code); !ok {
		return errors.New(message)
	}
	key, err := ensureMasterKey(data, password)
	if err != nil {
		return errors.New("Could not unlock encryption.")
	}
	if err := unlockVault(key); err != nil {
		return errors.New("Could not open the locker: " + err.Error())
	}
	return nil
}

func changePassword(currentPassword, code, newPassword string) error {
	authMutex.Lock()
	defer authMutex.Unlock()
	data, configured := loadAuth()
	if !configured {
		return errors.New("Could not read encryption settings.")
	}
	if len(newPassword) < minPasswordLength {
		return fmt.Errorf("New password needs at least %d characters.", minPasswordLength)
	}
	if ok, message := verifyCredentials(data, currentPassword, code); !ok {
		return errors.New(message)
	}
	// Re-wrap the master key under the new password so files never need re-encrypting.
	salt, err := hex.DecodeString(data.KdfSalt)
	if err != nil {
		return errors.New("Could not read encryption settings.")
	}
	key, err := unwrapKey(currentPassword, salt, data.WrappedKey)
	if err != nil {
		return errors.New("Wrong password or code.")
	}
	newSalt := randomBytes(16)
	wrapped, err := wrapKey(newPassword, newSalt, key)
	if err != nil {
		return errors.New("Could not re-encrypt the key.")
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(newPassword), bcrypt.DefaultCost)
	if err != nil {
		return errors.New("Could not secure password.")
	}
	data.PasswordHash = string(hash)
	data.KdfSalt = hex.EncodeToString(newSalt)
	data.WrappedKey = wrapped
	if err := saveAuth(data); err != nil {
		return errors.New("Could not save: " + err.Error())
	}
	return nil
}

// Switches to a new authenticator secret; needs the password and a code from the NEW entry.
func finishRelink(password, code, accountName string) error {
	authMutex.Lock()
	defer authMutex.Unlock()
	data, configured := loadAuth()
	if !configured {
		return errors.New("Could not read encryption settings.")
	}
	if locked, message := checkLockout(); locked {
		return errors.New(message)
	}
	if bcrypt.CompareHashAndPassword([]byte(data.PasswordHash), []byte(password)) != nil {
		registerFailure()
		return errors.New("Wrong password.")
	}
	step, ok := verifyTotp(pendingSecret, code)
	if pendingSecret == "" || !ok {
		return errors.New("That code doesn’t match the new QR code.")
	}
	data.TotpSecret = pendingSecret
	data.AccountName = accountName
	if err := saveAuth(data); err != nil {
		return errors.New("Could not save: " + err.Error())
	}
	pendingSecret = ""
	lastUsedStep = step
	return nil
}
